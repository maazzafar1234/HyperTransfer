//! Authenticated offline pairing over TCP.

use std::io::{self, Read, Write};

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};

use std::sync::{Arc, Mutex};

use std::sync::atomic::{AtomicBool, Ordering};

use std::thread;

use std::time::{Duration, Instant};

use serde::Serialize;
use uuid::Uuid;

use super::{
    DiscoveryError, DiscoveryResult, NETWORK_POLL_INTERVAL, PAIRING_BIND_PORT,
    PAIRING_CONNECT_TIMEOUT, PAIRING_IO_TIMEOUT, PAIRING_LISTEN_TIMEOUT, PAIRING_SESSION_TIMEOUT,
};

use super::network::{
    get_local_interfaces, validate_local_bind_address, validate_peer_endpoint, LocalInterface,
};

use super::peer::LocalDevice;

use super::mdns::MdnsAdvertisement;

use crate::protocol::{FrameKind, MAX_ENCRYPTED_RECORD_BYTES};

use crate::protocol::frame::Frame;

use crate::security::{SecurityError, MAX_HANDSHAKE_MESSAGE_BYTES};

use crate::security::identity::DeviceFingerprint;

use crate::security::session::{SecureHandshake, SecureSession, SessionRole};

// ==========================================
// PAIRING RECEIPT
// ==========================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingReceipt {
    pub peer_endpoint: SocketAddrV4,

    pub peer_fingerprint: String,
}

// ==========================================
// RECEIVER PAIRING PHASE
// ==========================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PairingPhase {
    Idle,

    Listening,

    Paired,

    Failed,

    Cancelled,
}

// ==========================================
// RECEIVER PAIRING STATUS
// ==========================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingStatus {
    pub phase: PairingPhase,

    pub endpoint: Option<SocketAddrV4>,

    pub advertising: bool,

    pub warning: Option<String>,

    pub receipt: Option<PairingReceipt>,

    pub error: Option<String>,
}

impl Default for PairingStatus {
    fn default() -> Self {
        Self {
            phase: PairingPhase::Idle,

            endpoint: None,

            advertising: false,

            warning: None,

            receipt: None,

            error: None,
        }
    }
}

// ==========================================
// INTERNAL RECEIVER STATE
// ==========================================

#[derive(Default)]
struct ReceiverState {
    status: PairingStatus,

    cancellation: Option<Arc<AtomicBool>>,
}

// ==========================================
// SHARED PAIRING STATE
// ==========================================

#[derive(Default)]
pub struct PairingState {
    receiver: Arc<Mutex<ReceiverState>>,
}

// ==========================================
// PAIRING STATE IMPLEMENTATION
// ==========================================

impl PairingState {
    // Return the current receiver status.
    pub fn status(&self) -> DiscoveryResult<PairingStatus> {
        let state = self
            .receiver
            .lock()
            .map_err(|_| DiscoveryError::StateUnavailable)?;

        Ok(state.status.clone())
    }

    // ==========================================
    // START RECEIVER PAIRING LISTENER
    // ==========================================

    pub fn start_receiver(
        &self,

        device: Arc<LocalDevice>,

        bind_address: Ipv4Addr,

        expected_peer: DeviceFingerprint,
    ) -> DiscoveryResult<PairingStatus> {
        // The trusted fingerprint must identify
        // another device.
        if expected_peer == device.fingerprint() {
            return Err(DiscoveryError::InvalidPairing(
                "Cannot pair with the local identity",
            ));
        }

        let interfaces = get_local_interfaces()?;

        validate_local_bind_address(bind_address, &interfaces)?;

        // Retain only the chosen local interface.
        let selected_interfaces: Vec<LocalInterface> = interfaces
            .into_iter()
            .filter(|interface| interface.address == bind_address)
            .collect();

        let mut state = self
            .receiver
            .lock()
            .map_err(|_| DiscoveryError::StateUnavailable)?;

        if state.cancellation.is_some() {
            return Err(DiscoveryError::Busy);
        }

        // Bind a real TCP listener.
        let listener = TcpListener::bind(SocketAddrV4::new(bind_address, PAIRING_BIND_PORT))?;

        listener.set_nonblocking(true)?;

        let endpoint = match listener.local_addr()? {
            SocketAddr::V4(address) => address,

            SocketAddr::V6(_) => {
                return Err(DiscoveryError::InvalidAddress(
                    "IPv6 pairing is not supported yet",
                ));
            }
        };

        // Start mDNS advertisement.
        // If advertisement fails, manual IP pairing
        // remains available.
        let (advertisement, warning) =
            match MdnsAdvertisement::start(device.as_ref(), endpoint, &selected_interfaces) {
                Ok(advertisement) => (Some(advertisement), None),

                Err(error) => (
                    None,
                    Some(format!(
                        "Automatic discovery unavailable. Use manual IP pairing: {}",
                        error,
                    )),
                ),
            };

        let cancellation = Arc::new(AtomicBool::new(false));

        state.status = PairingStatus {
            phase: PairingPhase::Listening,

            endpoint: Some(endpoint),

            advertising: advertisement.is_some(),

            warning,

            receipt: None,

            error: None,
        };

        state.cancellation = Some(Arc::clone(&cancellation));

        let shared_state = Arc::clone(&self.receiver);

        let worker = thread::Builder::new()
            .name("hypertransfer-pairing".to_string())
            .spawn(move || {
                let result = accept_pairing(
                    &listener,
                    device.as_ref(),
                    expected_peer,
                    &selected_interfaces,
                    cancellation.as_ref(),
                );

                // Stop advertising and accepting.
                drop(advertisement);

                drop(listener);

                // Publish the final receiver status.
                if let Ok(mut state) = shared_state.lock() {
                    state.status.endpoint = None;

                    state.status.advertising = false;

                    state.status.receipt = None;

                    state.status.error = None;

                    if cancellation.load(Ordering::Acquire) {
                        state.status.phase = PairingPhase::Cancelled;
                    } else {
                        match result {
                            Ok(receipt) => {
                                state.status.phase = PairingPhase::Paired;

                                state.status.receipt = Some(receipt);
                            }

                            Err(error) => {
                                state.status.phase = PairingPhase::Failed;

                                state.status.error = Some(error.to_string());
                            }
                        }
                    }

                    state.cancellation = None;
                }
            });

        if let Err(error) = worker {
            state.cancellation = None;

            state.status = PairingStatus {
                phase: PairingPhase::Failed,

                error: Some(error.to_string()),

                ..PairingStatus::default()
            };

            return Err(error.into());
        }

        Ok(state.status.clone())
    }

    // ==========================================
    // CANCEL RECEIVER PAIRING
    // ==========================================

    pub fn cancel_receiver(&self) -> DiscoveryResult<()> {
        let state = self
            .receiver
            .lock()
            .map_err(|_| DiscoveryError::StateUnavailable)?;

        let cancellation = state
            .cancellation
            .as_ref()
            .ok_or(DiscoveryError::NotRunning)?;

        // Request cancellation. The background
        // worker performs the actual cleanup.
        cancellation.store(true, Ordering::Release);

        Ok(())
    }
}

// ==========================================
// RECEIVER STATE CLEANUP
// ==========================================

impl Drop for PairingState {
    fn drop(&mut self) {
        if let Ok(state) = self.receiver.lock() {
            if let Some(cancellation) = &state.cancellation {
                cancellation.store(true, Ordering::Release);
            }
        }
    }
}

// ==========================================
// OUTBOUND DEVICE PAIRING
// ==========================================

pub fn pair_outbound(
    device: &LocalDevice,

    endpoint: SocketAddrV4,

    expected_peer: DeviceFingerprint,
) -> DiscoveryResult<PairingReceipt> {
    if expected_peer == device.fingerprint() {
        return Err(DiscoveryError::InvalidPairing(
            "Cannot pair with the local identity",
        ));
    }

    let interfaces = get_local_interfaces()?;

    // Prevent unsupported remote connections.
    validate_peer_endpoint(endpoint, &interfaces)?;

    // Establish an actual TCP connection.
    let mut stream =
        TcpStream::connect_timeout(&SocketAddr::V4(endpoint), PAIRING_CONNECT_TIMEOUT)?;

    stream.set_nonblocking(false)?;

    let deadline = Instant::now() + PAIRING_SESSION_TIMEOUT;

    // Perform the authenticated initiator handshake.
    let fingerprint = run_initiator(&mut stream, device, expected_peer, deadline, None)?;

    Ok(PairingReceipt {
        peer_endpoint: endpoint,

        peer_fingerprint: fingerprint.to_string(),
    })
}

// ==========================================
// ACCEPT INCOMING PAIRING CONNECTION
// ==========================================

fn accept_pairing(
    listener: &TcpListener,

    device: &LocalDevice,

    expected_peer: DeviceFingerprint,

    interfaces: &[LocalInterface],

    cancellation: &AtomicBool,
) -> DiscoveryResult<PairingReceipt> {
    let listen_deadline = Instant::now() + PAIRING_LISTEN_TIMEOUT;

    loop {
        remaining_time(listen_deadline, Some(cancellation))?;

        match listener.accept() {
            Ok((mut stream, remote)) => {
                let SocketAddr::V4(endpoint) = remote else {
                    continue;
                };

                // Reject unsupported incoming network
                // addresses without processing data.
                if validate_peer_endpoint(endpoint, interfaces).is_err() {
                    continue;
                }

                stream.set_nonblocking(false)?;

                let deadline = (Instant::now() + PAIRING_SESSION_TIMEOUT).min(listen_deadline);

                // One eligible connection attempt
                // per receiver invitation.
                let fingerprint = run_responder(
                    &mut stream,
                    device,
                    expected_peer,
                    deadline,
                    Some(cancellation),
                )?;

                return Ok(PairingReceipt {
                    peer_endpoint: endpoint,

                    peer_fingerprint: fingerprint.to_string(),
                });
            }

            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(NETWORK_POLL_INTERVAL);
            }

            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        }
    }
}

// ==========================================
// INITIATOR NOISE HANDSHAKE
// ==========================================

fn run_initiator(
    stream: &mut TcpStream,

    device: &LocalDevice,

    expected_peer: DeviceFingerprint,

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<DeviceFingerprint> {
    let mut handshake =
        SecureHandshake::new(SessionRole::Initiator, device.identity(), expected_peer)?;

    // Noise message 1.
    let message_1 = handshake.write_message()?;

    write_packet(
        stream,
        &message_1,
        MAX_HANDSHAKE_MESSAGE_BYTES,
        deadline,
        cancellation,
    )?;

    // Noise message 2.
    let message_2 = read_packet(stream, MAX_HANDSHAKE_MESSAGE_BYTES, deadline, cancellation)?;

    handshake.read_message(&message_2)?;

    // Noise message 3.
    let message_3 = handshake.write_message()?;

    write_packet(
        stream,
        &message_3,
        MAX_HANDSHAKE_MESSAGE_BYTES,
        deadline,
        cancellation,
    )?;

    let mut session = handshake.finish()?;

    // Send a fresh encrypted pairing challenge.
    let challenge = Uuid::new_v4();

    send_confirmation(stream, &mut session, challenge, deadline, cancellation)?;

    // Require the authenticated receiver to
    // return the same challenge.
    let reply = receive_confirmation(stream, &mut session, deadline, cancellation)?;

    if reply != challenge {
        return Err(DiscoveryError::InvalidPairing(
            "Pairing confirmation did not match",
        ));
    }

    let fingerprint = session.peer_fingerprint();

    session.close();

    Ok(fingerprint)
}

// ==========================================
// RESPONDER NOISE HANDSHAKE
// ==========================================

fn run_responder(
    stream: &mut TcpStream,

    device: &LocalDevice,

    expected_peer: DeviceFingerprint,

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<DeviceFingerprint> {
    let mut handshake =
        SecureHandshake::new(SessionRole::Responder, device.identity(), expected_peer)?;

    // Receive Noise message 1.
    let message_1 = read_packet(stream, MAX_HANDSHAKE_MESSAGE_BYTES, deadline, cancellation)?;

    handshake.read_message(&message_1)?;

    // Send Noise message 2.
    let message_2 = handshake.write_message()?;

    write_packet(
        stream,
        &message_2,
        MAX_HANDSHAKE_MESSAGE_BYTES,
        deadline,
        cancellation,
    )?;

    // Receive Noise message 3.
    let message_3 = read_packet(stream, MAX_HANDSHAKE_MESSAGE_BYTES, deadline, cancellation)?;

    handshake.read_message(&message_3)?;

    let mut session = handshake.finish()?;

    // Only an authenticated sender can provide
    // the encrypted pairing challenge.
    let challenge = receive_confirmation(stream, &mut session, deadline, cancellation)?;

    // Return the authenticated challenge.
    send_confirmation(stream, &mut session, challenge, deadline, cancellation)?;

    let fingerprint = session.peer_fingerprint();

    session.close();

    Ok(fingerprint)
}

// ==========================================
// SEND ENCRYPTED PAIRING CONFIRMATION
// ==========================================

fn send_confirmation(
    stream: &mut TcpStream,

    session: &mut SecureSession,

    challenge: Uuid,

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<()> {
    // Accept frames are used only as pairing-only
    // challenge messages on this dedicated socket.
    // No file transfer is started.
    let frame =
        Frame::transfer_control(FrameKind::Accept, challenge).map_err(SecurityError::from)?;

    let encrypted = session.encrypt_frame(&frame)?;

    write_packet(
        stream,
        &encrypted,
        MAX_ENCRYPTED_RECORD_BYTES,
        deadline,
        cancellation,
    )
}

// ==========================================
// RECEIVE ENCRYPTED PAIRING CONFIRMATION
// ==========================================

fn receive_confirmation(
    stream: &mut TcpStream,

    session: &mut SecureSession,

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<Uuid> {
    let encrypted = read_packet(stream, MAX_ENCRYPTED_RECORD_BYTES, deadline, cancellation)?;

    let frame = session.decrypt_frame(&encrypted)?;

    if frame.kind() != FrameKind::Accept {
        return Err(DiscoveryError::InvalidPairing(
            "Unexpected encrypted pairing confirmation",
        ));
    }

    let challenge = frame.read_transfer_id().map_err(SecurityError::from)?;

    Ok(challenge)
}

// ==========================================
// NETWORK DEADLINE AND CANCELLATION
// ==========================================

fn remaining_time(
    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<Duration> {
    if let Some(flag) = cancellation {
        if flag.load(Ordering::Acquire) {
            return Err(DiscoveryError::PairingRejected);
        }
    }

    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or(DiscoveryError::Timeout)?;

    if remaining.is_zero() {
        return Err(DiscoveryError::Timeout);
    }

    Ok(remaining)
}

// ==========================================
// BOUNDED TCP READ
// ==========================================

fn read_exact_deadline(
    stream: &mut TcpStream,

    buffer: &mut [u8],

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<()> {
    let mut offset = 0;

    while offset < buffer.len() {
        let remaining = remaining_time(deadline, cancellation)?;

        stream.set_read_timeout(Some(remaining.min(PAIRING_IO_TIMEOUT)))?;

        match stream.read(&mut buffer[offset..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Peer disconnected before packet completion",
                )
                .into());
            }

            Ok(count) => {
                offset += count;
            }

            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        }
    }

    Ok(())
}

// ==========================================
// BOUNDED TCP WRITE
// ==========================================

fn write_all_deadline(
    stream: &mut TcpStream,

    buffer: &[u8],

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<()> {
    let mut offset = 0;

    while offset < buffer.len() {
        let remaining = remaining_time(deadline, cancellation)?;

        stream.set_write_timeout(Some(remaining.min(PAIRING_IO_TIMEOUT)))?;

        match stream.write(&buffer[offset..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Unable to write pairing packet",
                )
                .into());
            }

            Ok(count) => {
                offset += count;
            }

            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        }
    }

    Ok(())
}

// ==========================================
// WRITE LENGTH-PREFIXED TCP PACKET
// ==========================================

fn write_packet(
    stream: &mut TcpStream,

    payload: &[u8],

    maximum_size: usize,

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<()> {
    if payload.is_empty() || payload.len() > maximum_size || payload.len() > u16::MAX as usize {
        return Err(DiscoveryError::InvalidPairing(
            "Invalid outgoing packet size",
        ));
    }

    let length = (payload.len() as u16).to_be_bytes();

    write_all_deadline(stream, &length, deadline, cancellation)?;

    write_all_deadline(stream, payload, deadline, cancellation)
}

// ==========================================
// READ LENGTH-PREFIXED TCP PACKET
// ==========================================

fn read_packet(
    stream: &mut TcpStream,

    maximum_size: usize,

    deadline: Instant,

    cancellation: Option<&AtomicBool>,
) -> DiscoveryResult<Vec<u8>> {
    let mut length = [0_u8; 2];

    read_exact_deadline(stream, &mut length, deadline, cancellation)?;

    let length = u16::from_be_bytes(length) as usize;

    // Reject invalid sizes before allocating memory.
    if length == 0 || length > maximum_size {
        return Err(DiscoveryError::InvalidPairing(
            "Invalid incoming packet size",
        ));
    }

    let mut payload = vec![0_u8; length];

    read_exact_deadline(stream, &mut payload, deadline, cancellation)?;

    Ok(payload)
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    use std::net::Shutdown;

    // Create two genuinely connected TCP sockets
    // on the local loopback interface.
    fn connected_streams() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();

        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();

        let (server, _) = listener.accept().unwrap();

        (client, server)
    }

    // TEST 1: Authenticated pairing over real TCP.
    #[test]
    fn authenticated_tcp_pairing_succeeds() {
        let sender = LocalDevice::new("Sender").unwrap();

        let receiver = LocalDevice::new("Receiver").unwrap();

        let sender_fp = sender.fingerprint();

        let receiver_fp = receiver.fingerprint();

        let (mut client, mut server) = connected_streams();

        let worker = thread::spawn(move || {
            run_responder(
                &mut server,
                &receiver,
                sender_fp,
                Instant::now() + PAIRING_SESSION_TIMEOUT,
                None,
            )
        });

        let result = run_initiator(
            &mut client,
            &sender,
            receiver_fp,
            Instant::now() + PAIRING_SESSION_TIMEOUT,
            None,
        )
        .unwrap();

        assert_eq!(result, receiver_fp);

        assert_eq!(worker.join().unwrap().unwrap(), sender_fp,);
    }

    // TEST 2: Reject untrusted receiver identity.
    #[test]
    fn tcp_pairing_rejects_untrusted_receiver() {
        let sender = LocalDevice::new("Sender").unwrap();

        let receiver = LocalDevice::new("Receiver").unwrap();

        let unexpected = LocalDevice::new("Unexpected").unwrap();

        let expected_sender = sender.fingerprint();

        let (mut client, mut server) = connected_streams();

        let worker = thread::spawn(move || {
            run_responder(
                &mut server,
                &receiver,
                expected_sender,
                Instant::now() + PAIRING_SESSION_TIMEOUT,
                None,
            )
        });

        let result = run_initiator(
            &mut client,
            &sender,
            unexpected.fingerprint(),
            Instant::now() + PAIRING_SESSION_TIMEOUT,
            None,
        );

        drop(client);

        assert!(matches!(
            result,
            Err(DiscoveryError::Security(
                SecurityError::PeerIdentityMismatch
            ))
        ));

        assert!(worker.join().unwrap().is_err());
    }

    // TEST 3: Reject untrusted sender identity.
    #[test]
    fn tcp_pairing_rejects_untrusted_sender() {
        let sender = LocalDevice::new("Sender").unwrap();

        let receiver = LocalDevice::new("Receiver").unwrap();

        let unexpected = LocalDevice::new("Unexpected").unwrap();

        let expected_receiver = receiver.fingerprint();

        let unexpected_sender = unexpected.fingerprint();

        let (mut client, mut server) = connected_streams();

        let worker = thread::spawn(move || {
            run_responder(
                &mut server,
                &receiver,
                unexpected_sender,
                Instant::now() + PAIRING_SESSION_TIMEOUT,
                None,
            )
        });

        let result = run_initiator(
            &mut client,
            &sender,
            expected_receiver,
            Instant::now() + PAIRING_SESSION_TIMEOUT,
            None,
        );

        assert!(result.is_err());

        assert!(matches!(
            worker.join().unwrap(),
            Err(DiscoveryError::Security(
                SecurityError::PeerIdentityMismatch
            ))
        ));
    }

    // TEST 4: Reject invalid incoming packet sizes.
    #[test]
    fn rejects_invalid_packet_sizes() {
        for length in [0_u16, 1025_u16] {
            let (mut client, mut server) = connected_streams();

            client.write_all(&length.to_be_bytes()).unwrap();

            assert!(read_packet(
                &mut server,
                MAX_HANDSHAKE_MESSAGE_BYTES,
                Instant::now() + PAIRING_SESSION_TIMEOUT,
                None,
            )
            .is_err());
        }
    }

    // TEST 5: Reject truncated TCP packets.
    #[test]
    fn rejects_truncated_packets() {
        let (mut client, mut server) = connected_streams();

        // Declare four bytes, but send only two.
        client.write_all(&4_u16.to_be_bytes()).unwrap();

        client.write_all(&[1_u8, 2_u8]).unwrap();

        client.shutdown(Shutdown::Write).unwrap();

        assert!(read_packet(
            &mut server,
            MAX_HANDSHAKE_MESSAGE_BYTES,
            Instant::now() + PAIRING_SESSION_TIMEOUT,
            None,
        )
        .is_err());
    }

    // TEST 6: Validate deadlines and cancellation.
    #[test]
    fn pairing_detects_deadline_and_cancellation() {
        assert!(matches!(
            remaining_time(Instant::now(), None,),
            Err(DiscoveryError::Timeout)
        ));

        let cancelled = AtomicBool::new(true);

        assert!(matches!(
            remaining_time(Instant::now() + PAIRING_SESSION_TIMEOUT, Some(&cancelled),),
            Err(DiscoveryError::PairingRejected)
        ));
    }

    // TEST 7: Verify initial receiver state.
    #[test]
    fn receiver_initial_state_is_idle() {
        let state = PairingState::default();

        let status = state.status().unwrap();

        assert_eq!(status.phase, PairingPhase::Idle,);

        assert!(status.endpoint.is_none());

        assert!(!status.advertising);

        assert!(matches!(
            state.cancel_receiver(),
            Err(DiscoveryError::NotRunning)
        ));
    }
}
