//! Authenticated TCP transport for offline file transfers.
//!
//! Provides bounded record framing, Noise authentication,
//! encrypted communication, deadlines and cancellation.

use std::io::{self, Read, Write};

use std::net::{Shutdown, SocketAddr, SocketAddrV4, TcpStream};

use std::sync::atomic::{AtomicBool, Ordering};

use std::time::{Duration, Instant};

use crate::discovery::{
    network::{
        get_local_interfaces, validate_local_bind_address, validate_peer_endpoint, LocalInterface,
    },
    DiscoveryError,
};

use crate::protocol::frame::Frame;

use crate::security::{SecurityError, MAX_HANDSHAKE_MESSAGE_BYTES};

use crate::security::identity::{DeviceFingerprint, DeviceIdentity};

use crate::security::session::{SecureHandshake, SecureSession, SessionRole};

use super::{
    TransferError, TransferResult, TRANSFER_AUTH_TIMEOUT, TRANSFER_CONNECT_TIMEOUT,
    TRANSFER_IO_POLL_TIMEOUT, TRANSFER_RECORD_BYTES, TRANSFER_RECORD_TIMEOUT,
};

// ============================================================
// TCP RECORD CONFIGURATION
// ============================================================

// Two-byte unsigned big-endian record length.
//
// Maximum record payload: 65,535 bytes.
const RECORD_PREFIX_BYTES: usize = 2;

// ============================================================
// AUTHENTICATED TRANSFER CONNECTION
// ============================================================

pub struct TransferConnection {
    stream: TcpStream,

    session: SecureSession,
}

// ============================================================
// OUTBOUND TCP CONNECTION
// ============================================================

impl TransferConnection {
    pub fn connect(
        endpoint: SocketAddrV4,
        identity: &DeviceIdentity,
        expected_peer: DeviceFingerprint,
        cancellation: &AtomicBool,
    ) -> TransferResult<Self> {
        check_cancellation(cancellation)?;

        if expected_peer == identity.fingerprint() {
            return Err(TransferError::InvalidState(
                "Cannot connect to the local identity",
            ));
        }

        let interfaces = get_local_interfaces()?;

        // Restrict offline mode to supported local networks.
        validate_peer_endpoint(endpoint, &interfaces)?;

        let stream =
            TcpStream::connect_timeout(&SocketAddr::V4(endpoint), TRANSFER_CONNECT_TIMEOUT)?;

        check_cancellation(cancellation)?;

        // Verify the actual network interface used by
        // the established connection.
        validate_connected_socket(&stream, &interfaces)?;

        Self::authenticate(
            stream,
            SessionRole::Initiator,
            identity,
            expected_peer,
            cancellation,
        )
    }

    // ========================================================
    // ACCEPT INCOMING TCP CONNECTION
    // ========================================================

    pub fn accept(
        stream: TcpStream,
        identity: &DeviceIdentity,
        expected_peer: DeviceFingerprint,
        cancellation: &AtomicBool,
    ) -> TransferResult<Self> {
        check_cancellation(cancellation)?;

        let interfaces = get_local_interfaces()?;

        validate_connected_socket(&stream, &interfaces)?;

        Self::authenticate(
            stream,
            SessionRole::Responder,
            identity,
            expected_peer,
            cancellation,
        )
    }

    // ========================================================
    // NOISE AUTHENTICATION
    // ========================================================

    pub(super) fn authenticate(
        mut stream: TcpStream,
        role: SessionRole,
        identity: &DeviceIdentity,
        expected_peer: DeviceFingerprint,
        cancellation: &AtomicBool,
    ) -> TransferResult<Self> {
        check_cancellation(cancellation)?;

        if expected_peer == identity.fingerprint() {
            return Err(TransferError::InvalidState(
                "Remote and local identities must differ",
            ));
        }

        configure_stream(&stream)?;

        let deadline = make_deadline(TRANSFER_AUTH_TIMEOUT)?;

        let mut handshake = SecureHandshake::new(role, identity, expected_peer)?;

        match role {
            // ================================================
            // INITIATOR HANDSHAKE
            // ================================================
            SessionRole::Initiator => {
                // Noise message 1.
                let message_1 = handshake.write_message()?;

                write_packet(
                    &mut stream,
                    &message_1,
                    MAX_HANDSHAKE_MESSAGE_BYTES,
                    deadline,
                    cancellation,
                )?;

                // Noise message 2.
                let message_2 = read_packet(
                    &mut stream,
                    MAX_HANDSHAKE_MESSAGE_BYTES,
                    deadline,
                    cancellation,
                )?;

                handshake.read_message(&message_2)?;

                // Noise message 3.
                let message_3 = handshake.write_message()?;

                write_packet(
                    &mut stream,
                    &message_3,
                    MAX_HANDSHAKE_MESSAGE_BYTES,
                    deadline,
                    cancellation,
                )?;
            }

            // ================================================
            // RESPONDER HANDSHAKE
            // ================================================
            SessionRole::Responder => {
                // Receive Noise message 1.
                let message_1 = read_packet(
                    &mut stream,
                    MAX_HANDSHAKE_MESSAGE_BYTES,
                    deadline,
                    cancellation,
                )?;

                handshake.read_message(&message_1)?;

                // Send Noise message 2.
                let message_2 = handshake.write_message()?;

                write_packet(
                    &mut stream,
                    &message_2,
                    MAX_HANDSHAKE_MESSAGE_BYTES,
                    deadline,
                    cancellation,
                )?;

                // Receive Noise message 3.
                let message_3 = read_packet(
                    &mut stream,
                    MAX_HANDSHAKE_MESSAGE_BYTES,
                    deadline,
                    cancellation,
                )?;

                handshake.read_message(&message_3)?;
            }
        }

        check_deadline(deadline, cancellation)?;

        // The existing security module validates the
        // independently trusted remote fingerprint.
        let session = handshake.finish()?;

        Ok(Self { stream, session })
    }

    // ========================================================
    // REMOTE DEVICE IDENTITY
    // ========================================================

    pub fn peer_fingerprint(&self) -> DeviceFingerprint {
        self.session.peer_fingerprint()
    }

    pub fn peer_address(&self) -> TransferResult<SocketAddr> {
        Ok(self.stream.peer_addr()?)
    }

    // ========================================================
    // SEND ENCRYPTED PROTOCOL FRAME
    // ========================================================

    pub fn send_frame(&mut self, frame: &Frame, cancellation: &AtomicBool) -> TransferResult<()> {
        let result = (|| -> TransferResult<()> {
            check_cancellation(cancellation)?;

            let deadline = make_deadline(TRANSFER_RECORD_TIMEOUT)?;

            // Reuse the authenticated Noise session.
            let encrypted = self.session.encrypt_frame(frame)?;

            write_packet(
                &mut self.stream,
                &encrypted,
                TRANSFER_RECORD_BYTES,
                deadline,
                cancellation,
            )
        })();

        // Never reuse a session after an incomplete
        // encrypted record or a cryptographic failure.
        if result.is_err() {
            self.close();
        }

        result
    }

    // ========================================================
    // RECEIVE ENCRYPTED PROTOCOL FRAME
    // ========================================================

    pub fn receive_frame(&mut self, cancellation: &AtomicBool) -> TransferResult<Frame> {
        self.receive_frame_with_timeout(TRANSFER_RECORD_TIMEOUT, cancellation)
    }

    // ========================================================
    // RECEIVE WITH A SPECIFIC DEADLINE
    // ========================================================

    pub fn receive_frame_with_timeout(
        &mut self,
        timeout: Duration,
        cancellation: &AtomicBool,
    ) -> TransferResult<Frame> {
        let result = (|| -> TransferResult<Frame> {
            check_cancellation(cancellation)?;

            let deadline = make_deadline(timeout)?;

            let encrypted = read_packet(
                &mut self.stream,
                TRANSFER_RECORD_BYTES,
                deadline,
                cancellation,
            )?;

            // Noise verifies the authentication tag
            // before accepting the protocol frame.
            let frame = self.session.decrypt_frame(&encrypted)?;

            Ok(frame)
        })();

        if result.is_err() {
            self.close();
        }

        result
    }

    // ========================================================
    // CONNECTION STATE
    // ========================================================

    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }

    pub fn close(&mut self) {
        self.session.close();

        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

// ============================================================
// CONNECTION CLEANUP
// ============================================================

impl Drop for TransferConnection {
    fn drop(&mut self) {
        self.close();
    }
}

// ============================================================
// LOCAL CONNECTION VALIDATION
// ============================================================

fn validate_connected_socket(
    stream: &TcpStream,
    interfaces: &[LocalInterface],
) -> TransferResult<()> {
    let SocketAddr::V4(local) = stream.local_addr()? else {
        return Err(
            DiscoveryError::InvalidAddress("Offline transfer currently supports IPv4").into(),
        );
    };

    let SocketAddr::V4(peer) = stream.peer_addr()? else {
        return Err(DiscoveryError::InvalidAddress("Unsupported remote address").into());
    };

    validate_local_bind_address(*local.ip(), interfaces)?;

    validate_peer_endpoint(peer, interfaces)?;

    let selected_interfaces: Vec<LocalInterface> = interfaces
        .iter()
        .filter(|interface| interface.address == *local.ip())
        .cloned()
        .collect();

    // Require the peer to be reachable through the
    // supported local subnet actually being used.
    validate_peer_endpoint(peer, &selected_interfaces)?;

    Ok(())
}

// ============================================================
// TCP SOCKET CONFIGURATION
// ============================================================

fn configure_stream(stream: &TcpStream) -> TransferResult<()> {
    stream.set_nonblocking(false)?;

    // Reduce unnecessary delay for small control messages.
    stream.set_nodelay(true)?;

    // Short polling timeouts allow cancellation checks
    // while waiting for socket operations.
    stream.set_read_timeout(Some(TRANSFER_IO_POLL_TIMEOUT))?;

    stream.set_write_timeout(Some(TRANSFER_IO_POLL_TIMEOUT))?;

    Ok(())
}

// ============================================================
// CANCELLATION CHECK
// ============================================================

fn check_cancellation(cancellation: &AtomicBool) -> TransferResult<()> {
    if cancellation.load(Ordering::Acquire) {
        return Err(TransferError::Cancelled);
    }

    Ok(())
}

// ============================================================
// DEADLINE MANAGEMENT
// ============================================================

fn make_deadline(timeout: Duration) -> TransferResult<Instant> {
    if timeout.is_zero() {
        return Err(TransferError::Timeout);
    }

    Instant::now()
        .checked_add(timeout)
        .ok_or(TransferError::InvalidState("Invalid network timeout"))
}

fn check_deadline(deadline: Instant, cancellation: &AtomicBool) -> TransferResult<()> {
    check_cancellation(cancellation)?;

    if Instant::now() >= deadline {
        return Err(TransferError::Timeout);
    }

    Ok(())
}

// ============================================================
// BOUNDED TCP WRITE
// ============================================================

fn write_all_deadline(
    stream: &mut TcpStream,
    buffer: &[u8],
    deadline: Instant,
    cancellation: &AtomicBool,
) -> TransferResult<()> {
    let mut offset = 0;

    while offset < buffer.len() {
        check_deadline(deadline, cancellation)?;

        match stream.write(&buffer[offset..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Peer stopped accepting data",
                )
                .into());
            }

            Ok(written) => {
                offset += written;
            }

            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        }
    }

    check_deadline(deadline, cancellation)
}

// ============================================================
// BOUNDED TCP READ
// ============================================================

fn read_exact_deadline(
    stream: &mut TcpStream,
    buffer: &mut [u8],
    deadline: Instant,
    cancellation: &AtomicBool,
) -> TransferResult<()> {
    let mut offset = 0;

    while offset < buffer.len() {
        check_deadline(deadline, cancellation)?;

        match stream.read(&mut buffer[offset..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Peer disconnected during transfer",
                )
                .into());
            }

            Ok(received) => {
                offset += received;
            }

            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        }
    }

    check_deadline(deadline, cancellation)
}

// ============================================================
// WRITE LENGTH-PREFIXED RECORD
// ============================================================

fn write_packet(
    stream: &mut TcpStream,
    payload: &[u8],
    maximum_size: usize,
    deadline: Instant,
    cancellation: &AtomicBool,
) -> TransferResult<()> {
    if payload.is_empty() || payload.len() > maximum_size || payload.len() > u16::MAX as usize {
        return Err(TransferError::InvalidRecord(
            "Outgoing packet exceeds allowed size",
        ));
    }

    // Combine the record prefix and ciphertext into
    // one bounded buffer to avoid a separate tiny write.
    let mut packet = Vec::with_capacity(RECORD_PREFIX_BYTES + payload.len());

    packet.extend_from_slice(&(payload.len() as u16).to_be_bytes());

    packet.extend_from_slice(payload);

    write_all_deadline(stream, &packet, deadline, cancellation)
}

// ============================================================
// READ LENGTH-PREFIXED RECORD
// ============================================================

fn read_packet(
    stream: &mut TcpStream,
    maximum_size: usize,
    deadline: Instant,
    cancellation: &AtomicBool,
) -> TransferResult<Vec<u8>> {
    let mut prefix = [0_u8; RECORD_PREFIX_BYTES];

    read_exact_deadline(stream, &mut prefix, deadline, cancellation)?;

    let length = u16::from_be_bytes(prefix) as usize;

    // Never allocate memory for an unvalidated peer
    // supplied record length.
    if length == 0 || length > maximum_size {
        return Err(TransferError::InvalidRecord(
            "Incoming packet exceeds allowed size",
        ));
    }

    let mut payload = vec![0_u8; length];

    read_exact_deadline(stream, &mut payload, deadline, cancellation)?;

    Ok(payload)
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    use std::net::TcpListener;
    use std::thread;

    use uuid::Uuid;

    use crate::protocol::FrameKind;

    // ========================================================
    // CREATE LOCAL TEST SOCKETS
    // ========================================================

    fn connected_streams() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();

        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();

        let (server, _) = listener.accept().unwrap();

        (client, server)
    }

    // ========================================================
    // TEST 1: ENCRYPTED TCP COMMUNICATION
    // ========================================================

    #[test]
    fn authenticated_tcp_transport_works() {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let sender_fp = sender.fingerprint();

        let receiver_fp = receiver.fingerprint();

        let (client, server) = connected_streams();

        let transfer_id = Uuid::new_v4();

        let worker = thread::spawn(move || {
            let cancellation = AtomicBool::new(false);

            let mut connection = TransferConnection::authenticate(
                server,
                SessionRole::Responder,
                &receiver,
                sender_fp,
                &cancellation,
            )
            .unwrap();

            assert_eq!(connection.peer_fingerprint(), sender_fp);

            let frame = connection.receive_frame(&cancellation).unwrap();

            assert_eq!(frame.kind(), FrameKind::Accept);

            assert_eq!(frame.read_transfer_id().unwrap(), transfer_id);

            let reply = Frame::transfer_control(FrameKind::TransferAck, transfer_id).unwrap();

            connection.send_frame(&reply, &cancellation).unwrap();
        });

        let cancellation = AtomicBool::new(false);

        let mut connection = TransferConnection::authenticate(
            client,
            SessionRole::Initiator,
            &sender,
            receiver_fp,
            &cancellation,
        )
        .unwrap();

        assert_eq!(connection.peer_fingerprint(), receiver_fp);

        let frame = Frame::transfer_control(FrameKind::Accept, transfer_id).unwrap();

        connection.send_frame(&frame, &cancellation).unwrap();

        let reply = connection.receive_frame(&cancellation).unwrap();

        assert_eq!(reply.kind(), FrameKind::TransferAck);

        assert_eq!(reply.read_transfer_id().unwrap(), transfer_id);

        worker.join().unwrap();
    }

    // ========================================================
    // TEST 2: REJECT UNTRUSTED RECEIVER
    // ========================================================

    #[test]
    fn rejects_untrusted_remote_identity() {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let unexpected = DeviceIdentity::generate().unwrap();

        let sender_fp = sender.fingerprint();

        let wrong_fingerprint = unexpected.fingerprint();

        let (client, server) = connected_streams();

        let worker = thread::spawn(move || {
            let cancellation = AtomicBool::new(false);

            TransferConnection::authenticate(
                server,
                SessionRole::Responder,
                &receiver,
                sender_fp,
                &cancellation,
            )
        });

        let cancellation = AtomicBool::new(false);

        let result = TransferConnection::authenticate(
            client,
            SessionRole::Initiator,
            &sender,
            wrong_fingerprint,
            &cancellation,
        );

        assert!(matches!(
            result,
            Err(TransferError::Security(SecurityError::PeerIdentityMismatch))
        ));

        assert!(worker.join().unwrap().is_err());
    }

    // ========================================================
    // TEST 3: INVALID RECORD LENGTH
    // ========================================================

    #[test]
    fn rejects_invalid_record_length() {
        let (mut client, mut server) = connected_streams();

        configure_stream(&server).unwrap();

        client.write_all(&[0, 0]).unwrap();

        let cancellation = AtomicBool::new(false);

        let result = read_packet(
            &mut server,
            TRANSFER_RECORD_BYTES,
            make_deadline(Duration::from_secs(1)).unwrap(),
            &cancellation,
        );

        assert!(matches!(result, Err(TransferError::InvalidRecord(_))));
    }

    // ========================================================
    // TEST 4: HANDSHAKE RECORD LIMIT
    // ========================================================

    #[test]
    fn rejects_oversized_handshake_record() {
        let (mut client, mut server) = connected_streams();

        configure_stream(&server).unwrap();

        let oversized = (MAX_HANDSHAKE_MESSAGE_BYTES + 1) as u16;

        client.write_all(&oversized.to_be_bytes()).unwrap();

        let cancellation = AtomicBool::new(false);

        let result = read_packet(
            &mut server,
            MAX_HANDSHAKE_MESSAGE_BYTES,
            make_deadline(Duration::from_secs(1)).unwrap(),
            &cancellation,
        );

        assert!(matches!(result, Err(TransferError::InvalidRecord(_))));
    }

    // ========================================================
    // TEST 5: CANCELLATION
    // ========================================================

    #[test]
    fn cancelled_network_operations_are_rejected() {
        let cancellation = AtomicBool::new(true);

        assert!(matches!(
            check_cancellation(&cancellation),
            Err(TransferError::Cancelled)
        ));
    }

    // ========================================================
    // TEST 6: DEADLINE EXPIRATION
    // ========================================================

    #[test]
    fn expired_network_deadline_is_rejected() {
        let cancellation = AtomicBool::new(false);

        assert!(matches!(
            check_deadline(Instant::now(), &cancellation,),
            Err(TransferError::Timeout)
        ));
    }
}
