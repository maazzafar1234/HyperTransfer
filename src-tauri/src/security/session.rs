//! Authenticated Noise handshake and encrypted transport sessions.

use snow::{Builder, HandshakeState, TransportState};

use snow::params::NoiseParams;

use super::{
    SecurityError, SecurityResult, MAX_HANDSHAKE_MESSAGE_BYTES, NOISE_PATTERN, NOISE_PROLOGUE,
};

use super::identity::{DeviceFingerprint, DeviceIdentity};

use crate::protocol::frame::Frame;

use crate::protocol::{
    AEAD_TAG_BYTES, FRAME_HEADER_BYTES, MAX_ENCRYPTED_RECORD_BYTES, MAX_PLAINTEXT_RECORD_BYTES,
};

// ==========================================
// SESSION ROLES
// ==========================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRole {
    Initiator,

    Responder,
}

// ==========================================
// SECURE HANDSHAKE STRUCTURE
// ==========================================

pub struct SecureHandshake {
    state: Option<HandshakeState>,

    expected_peer: DeviceFingerprint,
}

// ==========================================
// SECURE HANDSHAKE IMPLEMENTATION
// ==========================================

impl SecureHandshake {
    // Initialize Noise XX handshake using the local
    // identity and an independently trusted peer.
    pub fn new(
        role: SessionRole,

        identity: &DeviceIdentity,

        expected_peer: DeviceFingerprint,
    ) -> SecurityResult<Self> {
        let params: NoiseParams = NOISE_PATTERN.parse()?;

        let builder = Builder::new(params)
            .local_private_key(identity.private_key())?
            .prologue(NOISE_PROLOGUE)?;

        let state = match role {
            SessionRole::Initiator => builder.build_initiator()?,

            SessionRole::Responder => builder.build_responder()?,
        };

        Ok(Self {
            state: Some(state),

            expected_peer,
        })
    }

    // ==========================================
    // WRITE HANDSHAKE MESSAGE
    // ==========================================

    pub fn write_message(&mut self) -> SecurityResult<Vec<u8>> {
        let mut state = self.state.take().ok_or(SecurityError::SessionClosed)?;

        if state.is_handshake_finished() || !state.is_my_turn() {
            return Err(SecurityError::InvalidHandshake(
                "Unexpected handshake write operation",
            ));
        }

        let mut message = vec![0_u8; MAX_HANDSHAKE_MESSAGE_BYTES];

        // No application data is permitted
        // during the handshake.
        let written = state.write_message(&[], &mut message)?;

        message.truncate(written);

        // Restore the session only on success.
        self.state = Some(state);

        Ok(message)
    }

    // ==========================================
    // READ HANDSHAKE MESSAGE
    // ==========================================

    pub fn read_message(&mut self, message: &[u8]) -> SecurityResult<()> {
        let mut state = self.state.take().ok_or(SecurityError::SessionClosed)?;

        if state.is_handshake_finished() || state.is_my_turn() {
            return Err(SecurityError::InvalidHandshake(
                "Unexpected handshake read operation",
            ));
        }

        if message.is_empty() || message.len() > MAX_HANDSHAKE_MESSAGE_BYTES {
            return Err(SecurityError::InvalidHandshake(
                "Invalid handshake message size",
            ));
        }

        let mut payload = vec![0_u8; MAX_HANDSHAKE_MESSAGE_BYTES];

        let read = state.read_message(message, &mut payload)?;

        // Reject unexpected application data.
        if read != 0 {
            return Err(SecurityError::InvalidHandshake(
                "Handshake payload must be empty",
            ));
        }

        // Verify the remote static public key as
        // soon as Noise makes it available.
        if let Some(remote_key) = state.get_remote_static() {
            self.expected_peer.verify_public_key(remote_key)?;
        }

        self.state = Some(state);

        Ok(())
    }

    // ==========================================
    // HANDSHAKE STATUS
    // ==========================================

    pub fn is_finished(&self) -> bool {
        self.state
            .as_ref()
            .map(|state| state.is_handshake_finished())
            .unwrap_or(false)
    }

    pub fn is_closed(&self) -> bool {
        self.state.is_none()
    }

    // ==========================================
    // COMPLETE SECURE HANDSHAKE
    // ==========================================

    pub fn finish(mut self) -> SecurityResult<SecureSession> {
        let state = self.state.take().ok_or(SecurityError::SessionClosed)?;

        // Do not allow incomplete handshakes.
        if !state.is_handshake_finished() {
            return Err(SecurityError::HandshakeIncomplete);
        }

        // Remote static identity is mandatory.
        let remote_key = state
            .get_remote_static()
            .ok_or(SecurityError::InvalidIdentity(
                "Remote public key is unavailable",
            ))?;

        // Verify the trusted device again before
        // transitioning into encrypted transport.
        self.expected_peer.verify_public_key(remote_key)?;

        let transport = state.into_transport_mode()?;

        Ok(SecureSession {
            state: Some(transport),

            peer_fingerprint: self.expected_peer,
        })
    }
}

// ==========================================
// ENCRYPTED SESSION STRUCTURE
// ==========================================

pub struct SecureSession {
    state: Option<TransportState>,

    peer_fingerprint: DeviceFingerprint,
}

// ==========================================
// ENCRYPTED SESSION IMPLEMENTATION
// ==========================================

impl SecureSession {
    // Return the authenticated peer fingerprint.
    pub fn peer_fingerprint(&self) -> DeviceFingerprint {
        self.peer_fingerprint
    }

    // ==========================================
    // ENCRYPT PROTOCOL FRAME
    // ==========================================

    pub fn encrypt_frame(&mut self, frame: &Frame) -> SecurityResult<Vec<u8>> {
        let mut state = self.state.take().ok_or(SecurityError::SessionClosed)?;

        let plaintext = frame.encode();

        if plaintext.len() > MAX_PLAINTEXT_RECORD_BYTES {
            return Err(SecurityError::InvalidRecord(
                "Plaintext exceeds allowed record size",
            ));
        }

        let expected_length = plaintext.len() + AEAD_TAG_BYTES;

        let mut ciphertext = vec![0_u8; expected_length];

        let written = state.write_message(&plaintext, &mut ciphertext)?;

        if written != expected_length {
            return Err(SecurityError::InvalidRecord(
                "Unexpected encrypted record length",
            ));
        }

        ciphertext.truncate(written);

        self.state = Some(state);

        Ok(ciphertext)
    }

    // ==========================================
    // DECRYPT PROTOCOL FRAME
    // ==========================================

    pub fn decrypt_frame(&mut self, ciphertext: &[u8]) -> SecurityResult<Frame> {
        let mut state = self.state.take().ok_or(SecurityError::SessionClosed)?;

        // Reject invalid encrypted record sizes
        // before allocating a plaintext buffer.
        if ciphertext.len() < FRAME_HEADER_BYTES + AEAD_TAG_BYTES
            || ciphertext.len() > MAX_ENCRYPTED_RECORD_BYTES
        {
            return Err(SecurityError::InvalidRecord(
                "Invalid encrypted record size",
            ));
        }

        let expected_length = ciphertext.len() - AEAD_TAG_BYTES;

        let mut plaintext = vec![0_u8; expected_length];

        // Noise verifies authentication data
        // before plaintext is accepted.
        let read = state.read_message(ciphertext, &mut plaintext)?;

        if read != expected_length {
            return Err(SecurityError::InvalidRecord(
                "Unexpected decrypted record length",
            ));
        }

        // Validate the decoded protocol frame.
        let frame = Frame::decode(&plaintext[..read])?;

        self.state = Some(state);

        Ok(frame)
    }

    // ==========================================
    // SESSION MANAGEMENT
    // ==========================================

    pub fn is_closed(&self) -> bool {
        self.state.is_none()
    }

    pub fn close(&mut self) {
        self.state = None;
    }
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    use uuid::Uuid;

    use crate::protocol::{FrameKind, MAX_CHUNK_BYTES};

    // Create two authenticated in-memory sessions.
    fn connected_sessions() -> (SecureSession, SecureSession) {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let mut initiator =
            SecureHandshake::new(SessionRole::Initiator, &sender, receiver.fingerprint()).unwrap();

        let mut responder =
            SecureHandshake::new(SessionRole::Responder, &receiver, sender.fingerprint()).unwrap();

        // Noise XX message 1.
        let message_1 = initiator.write_message().unwrap();

        responder.read_message(&message_1).unwrap();

        // Noise XX message 2.
        let message_2 = responder.write_message().unwrap();

        initiator.read_message(&message_2).unwrap();

        // Noise XX message 3.
        let message_3 = initiator.write_message().unwrap();

        responder.read_message(&message_3).unwrap();

        assert!(initiator.is_finished());

        assert!(responder.is_finished());

        let initiator_session = initiator.finish().unwrap();

        let responder_session = responder.finish().unwrap();

        assert_eq!(initiator_session.peer_fingerprint(), receiver.fingerprint(),);

        assert_eq!(responder_session.peer_fingerprint(), sender.fingerprint(),);

        (initiator_session, responder_session)
    }

    // TEST 1: Encrypt and decrypt bidirectionally.
    #[test]
    fn authenticated_encrypted_communication() {
        let (mut sender, mut receiver) = connected_sessions();

        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::Accept, transfer_id).unwrap();

        let encrypted = sender.encrypt_frame(&frame).unwrap();

        let decrypted = receiver.decrypt_frame(&encrypted).unwrap();

        assert_eq!(frame, decrypted);

        // Test communication in the opposite direction.
        let reply = Frame::transfer_control(FrameKind::TransferAck, transfer_id).unwrap();

        let encrypted_reply = receiver.encrypt_frame(&reply).unwrap();

        let decrypted_reply = sender.decrypt_frame(&encrypted_reply).unwrap();

        assert_eq!(reply, decrypted_reply);
    }

    // TEST 2: Reject an untrusted responder.
    #[test]
    fn rejects_untrusted_responder() {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let unexpected = DeviceIdentity::generate().unwrap();

        let mut initiator =
            SecureHandshake::new(SessionRole::Initiator, &sender, unexpected.fingerprint())
                .unwrap();

        let mut responder =
            SecureHandshake::new(SessionRole::Responder, &receiver, sender.fingerprint()).unwrap();

        let message_1 = initiator.write_message().unwrap();

        responder.read_message(&message_1).unwrap();

        let message_2 = responder.write_message().unwrap();

        assert!(matches!(
            initiator.read_message(&message_2),
            Err(SecurityError::PeerIdentityMismatch)
        ));

        assert!(initiator.is_closed());
    }

    // TEST 3: Reject an untrusted initiator.
    #[test]
    fn rejects_untrusted_initiator() {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let unexpected = DeviceIdentity::generate().unwrap();

        let mut initiator =
            SecureHandshake::new(SessionRole::Initiator, &sender, receiver.fingerprint()).unwrap();

        let mut responder =
            SecureHandshake::new(SessionRole::Responder, &receiver, unexpected.fingerprint())
                .unwrap();

        let message_1 = initiator.write_message().unwrap();

        responder.read_message(&message_1).unwrap();

        let message_2 = responder.write_message().unwrap();

        initiator.read_message(&message_2).unwrap();

        let message_3 = initiator.write_message().unwrap();

        assert!(matches!(
            responder.read_message(&message_3),
            Err(SecurityError::PeerIdentityMismatch)
        ));

        assert!(responder.is_closed());
    }

    // TEST 4: Reject an incomplete handshake.
    #[test]
    fn rejects_incomplete_handshake() {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let handshake =
            SecureHandshake::new(SessionRole::Initiator, &sender, receiver.fingerprint()).unwrap();

        assert!(matches!(
            handshake.finish(),
            Err(SecurityError::HandshakeIncomplete)
        ));
    }

    // TEST 5: Detect modified ciphertext.
    #[test]
    fn rejects_tampered_ciphertext() {
        let (mut sender, mut receiver) = connected_sessions();

        let frame = Frame::transfer_control(FrameKind::Accept, Uuid::new_v4()).unwrap();

        let mut encrypted = sender.encrypt_frame(&frame).unwrap();

        let last = encrypted.len() - 1;

        encrypted[last] ^= 1;

        assert!(receiver.decrypt_frame(&encrypted).is_err());

        assert!(receiver.is_closed());
    }

    // TEST 6: Reject replayed encrypted records.
    #[test]
    fn rejects_replayed_ciphertext() {
        let (mut sender, mut receiver) = connected_sessions();

        let frame = Frame::transfer_control(FrameKind::Accept, Uuid::new_v4()).unwrap();

        let encrypted = sender.encrypt_frame(&frame).unwrap();

        assert!(receiver.decrypt_frame(&encrypted).is_ok());

        // Replaying the same encrypted record fails.
        assert!(receiver.decrypt_frame(&encrypted).is_err());

        assert!(receiver.is_closed());
    }

    // TEST 7: Reject invalid encrypted record sizes.
    #[test]
    fn rejects_invalid_record_sizes() {
        let (_, mut receiver) = connected_sessions();

        assert!(receiver.decrypt_frame(&[]).is_err());

        assert!(receiver.is_closed());

        let (_, mut receiver) = connected_sessions();

        let oversized = vec![0_u8; MAX_ENCRYPTED_RECORD_BYTES + 1];

        assert!(receiver.decrypt_frame(&oversized).is_err());

        assert!(receiver.is_closed());
    }

    // TEST 8: Encrypt a maximum-sized file chunk.
    #[test]
    fn maximum_chunk_encryption_round_trip() {
        let (mut sender, mut receiver) = connected_sessions();

        let data = vec![42_u8; MAX_CHUNK_BYTES];

        let frame =
            Frame::file_chunk(Uuid::new_v4(), Uuid::new_v4(), 1_000_000_000_000, &data).unwrap();

        let encrypted = sender.encrypt_frame(&frame).unwrap();

        assert!(encrypted.len() <= MAX_ENCRYPTED_RECORD_BYTES);

        let decrypted = receiver.decrypt_frame(&encrypted).unwrap();

        let chunk = decrypted.read_chunk().unwrap();

        assert_eq!(chunk.data, data.as_slice(),);

        assert_eq!(chunk.offset, 1_000_000_000_000,);
    }

    // TEST 9: Reject malformed handshake input.
    #[test]
    fn rejects_invalid_handshake_messages() {
        let sender = DeviceIdentity::generate().unwrap();

        let receiver = DeviceIdentity::generate().unwrap();

        let mut handshake =
            SecureHandshake::new(SessionRole::Responder, &receiver, sender.fingerprint()).unwrap();

        assert!(handshake.read_message(&[]).is_err());

        assert!(handshake.is_closed());
    }
}
