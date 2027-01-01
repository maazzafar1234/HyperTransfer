//! Binary frame encoding and decoding for HyperTransfer.

use uuid::Uuid;

use super::manifest::TransferManifest;

use super::{
    validate_version, FrameKind, ProtocolError, CHUNK_HEADER_BYTES, FRAME_HEADER_BYTES,
    MAX_CHUNK_BYTES, MAX_FRAME_BODY_BYTES, MAX_PLAINTEXT_RECORD_BYTES, PROTOCOL_MAGIC,
    PROTOCOL_VERSION,
};

// ==========================================
// FILE CHUNK
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk<'a> {
    pub transfer_id: Uuid,

    pub file_id: Uuid,

    pub offset: u64,

    pub data: &'a [u8],
}

impl FileChunk<'_> {
    pub fn end_offset(&self) -> Result<u64, ProtocolError> {
        self.offset
            .checked_add(self.data.len() as u64)
            .ok_or(ProtocolError::InvalidFrame("Chunk offset overflow"))
    }

    pub fn validate_range(&self, file_size: u64) -> Result<(), ProtocolError> {
        if self.end_offset()? > file_size {
            return Err(ProtocolError::InvalidFrame(
                "Chunk exceeds declared file size",
            ));
        }

        Ok(())
    }
}

// ==========================================
// PROTOCOL FRAME
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    kind: FrameKind,

    body: Vec<u8>,
}

impl Frame {
    // ==========================================
    // CREATE FRAME
    // ==========================================

    pub fn new(kind: FrameKind, body: Vec<u8>) -> Result<Self, ProtocolError> {
        validate_body(kind, &body)?;

        Ok(Self { kind, body })
    }

    pub fn kind(&self) -> FrameKind {
        self.kind
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }

    // ==========================================
    // ENCODE FRAME
    // ==========================================

    pub fn encode(&self) -> Vec<u8> {
        let mut encoded = Vec::with_capacity(FRAME_HEADER_BYTES + self.body.len());

        // Protocol signature.
        encoded.extend_from_slice(&PROTOCOL_MAGIC);

        // Protocol version.
        encoded.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());

        // Message type.
        encoded.push(self.kind as u8);

        // Body length.
        encoded.extend_from_slice(&(self.body.len() as u32).to_be_bytes());

        // Message body.
        encoded.extend_from_slice(&self.body);

        encoded
    }

    // ==========================================
    // DECODE FRAME
    // ==========================================

    pub fn decode(encoded: &[u8]) -> Result<Self, ProtocolError> {
        if encoded.len() < FRAME_HEADER_BYTES {
            return Err(ProtocolError::InvalidLength);
        }

        if encoded.len() > MAX_PLAINTEXT_RECORD_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        // Validate protocol signature.
        if &encoded[0..4] != PROTOCOL_MAGIC.as_slice() {
            return Err(ProtocolError::InvalidMagic);
        }

        // Read and verify version.
        let version = u16::from_be_bytes([encoded[4], encoded[5]]);

        validate_version(version)?;

        // Validate message type.
        let kind = FrameKind::try_from(encoded[6])?;

        // Read declared body length.
        let body_length =
            u32::from_be_bytes([encoded[7], encoded[8], encoded[9], encoded[10]]) as usize;

        if body_length > MAX_FRAME_BODY_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        // Reject incomplete or oversized frames.
        if encoded.len() != FRAME_HEADER_BYTES + body_length {
            return Err(ProtocolError::InvalidLength);
        }

        let body = &encoded[FRAME_HEADER_BYTES..];

        // Validate untrusted data before copying it.
        validate_body(kind, body)?;

        Ok(Self {
            kind,
            body: body.to_vec(),
        })
    }

    // ==========================================
    // MANIFEST FRAME
    // ==========================================

    pub fn manifest(manifest: &TransferManifest) -> Result<Self, ProtocolError> {
        Self::new(FrameKind::Manifest, manifest.to_bytes()?)
    }

    pub fn read_manifest(&self) -> Result<TransferManifest, ProtocolError> {
        if self.kind != FrameKind::Manifest {
            return Err(ProtocolError::InvalidFrame("Expected manifest frame"));
        }

        TransferManifest::from_bytes(&self.body)
    }

    // ==========================================
    // TRANSFER CONTROL FRAMES
    // ==========================================

    pub fn transfer_control(kind: FrameKind, transfer_id: Uuid) -> Result<Self, ProtocolError> {
        if !is_transfer_control(kind) {
            return Err(ProtocolError::InvalidFrame(
                "Invalid transfer control message",
            ));
        }

        Self::new(kind, transfer_id.as_bytes().to_vec())
    }

    pub fn read_transfer_id(&self) -> Result<Uuid, ProtocolError> {
        if !is_transfer_control(self.kind) {
            return Err(ProtocolError::InvalidFrame(
                "Expected transfer control frame",
            ));
        }

        parse_id(&self.body)
    }

    // ==========================================
    // CREATE FILE CHUNK
    // ==========================================

    pub fn file_chunk(
        transfer_id: Uuid,
        file_id: Uuid,
        offset: u64,
        data: &[u8],
    ) -> Result<Self, ProtocolError> {
        if data.is_empty() {
            return Err(ProtocolError::InvalidFrame("File chunk cannot be empty"));
        }

        if data.len() > MAX_CHUNK_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        let mut body = Vec::with_capacity(CHUNK_HEADER_BYTES + data.len());

        body.extend_from_slice(transfer_id.as_bytes());

        body.extend_from_slice(file_id.as_bytes());

        body.extend_from_slice(&offset.to_be_bytes());

        body.extend_from_slice(data);

        Self::new(FrameKind::FileChunk, body)
    }

    // ==========================================
    // READ FILE CHUNK
    // ==========================================

    pub fn read_chunk(&self) -> Result<FileChunk<'_>, ProtocolError> {
        if self.kind != FrameKind::FileChunk {
            return Err(ProtocolError::InvalidFrame("Expected file chunk frame"));
        }

        parse_chunk(&self.body)
    }

    // ==========================================
    // FILE COMPLETION
    // ==========================================

    pub fn file_complete(
        transfer_id: Uuid,
        file_id: Uuid,
        digest: [u8; 32],
    ) -> Result<Self, ProtocolError> {
        let mut body = Vec::with_capacity(64);

        body.extend_from_slice(transfer_id.as_bytes());

        body.extend_from_slice(file_id.as_bytes());

        body.extend_from_slice(&digest);

        Self::new(FrameKind::FileComplete, body)
    }

    pub fn read_file_complete(&self) -> Result<(Uuid, Uuid, [u8; 32]), ProtocolError> {
        if self.kind != FrameKind::FileComplete {
            return Err(ProtocolError::InvalidFrame(
                "Expected file completion frame",
            ));
        }

        let transfer_id = parse_id(&self.body[0..16])?;

        let file_id = parse_id(&self.body[16..32])?;

        let mut digest = [0_u8; 32];

        digest.copy_from_slice(&self.body[32..64]);

        Ok((transfer_id, file_id, digest))
    }

    // ==========================================
    // FILE ACKNOWLEDGEMENT
    // ==========================================

    pub fn file_ack(transfer_id: Uuid, file_id: Uuid) -> Result<Self, ProtocolError> {
        let mut body = Vec::with_capacity(32);

        body.extend_from_slice(transfer_id.as_bytes());

        body.extend_from_slice(file_id.as_bytes());

        Self::new(FrameKind::FileAck, body)
    }

    pub fn read_file_ack(&self) -> Result<(Uuid, Uuid), ProtocolError> {
        if self.kind != FrameKind::FileAck {
            return Err(ProtocolError::InvalidFrame(
                "Expected file acknowledgement frame",
            ));
        }

        Ok((parse_id(&self.body[0..16])?, parse_id(&self.body[16..32])?))
    }
}

// ==========================================
// UUID VALIDATION
// ==========================================

fn parse_id(data: &[u8]) -> Result<Uuid, ProtocolError> {
    let id =
        Uuid::from_slice(data).map_err(|_| ProtocolError::InvalidFrame("Invalid identifier"))?;

    if id.is_nil() {
        return Err(ProtocolError::InvalidFrame("Identifier cannot be empty"));
    }

    Ok(id)
}

// ==========================================
// CONTROL MESSAGE TYPES
// ==========================================

fn is_transfer_control(kind: FrameKind) -> bool {
    matches!(
        kind,
        FrameKind::Accept
            | FrameKind::Reject
            | FrameKind::Cancel
            | FrameKind::TransferComplete
            | FrameKind::TransferAck
    )
}

// ==========================================
// CHUNK DECODING
// ==========================================

fn parse_chunk(body: &[u8]) -> Result<FileChunk<'_>, ProtocolError> {
    if body.len() <= CHUNK_HEADER_BYTES {
        return Err(ProtocolError::InvalidLength);
    }

    if body.len() > CHUNK_HEADER_BYTES + MAX_CHUNK_BYTES {
        return Err(ProtocolError::FrameTooLarge);
    }

    let transfer_id = parse_id(&body[0..16])?;

    let file_id = parse_id(&body[16..32])?;

    let mut offset_bytes = [0_u8; 8];

    offset_bytes.copy_from_slice(&body[32..40]);

    let offset = u64::from_be_bytes(offset_bytes);

    let chunk = FileChunk {
        transfer_id,

        file_id,

        offset,

        data: &body[CHUNK_HEADER_BYTES..],
    };

    // Reject offset arithmetic overflow.
    chunk.end_offset()?;

    Ok(chunk)
}

// ==========================================
// MESSAGE BODY VALIDATION
// ==========================================

fn validate_body(kind: FrameKind, body: &[u8]) -> Result<(), ProtocolError> {
    if body.len() > MAX_FRAME_BODY_BYTES {
        return Err(ProtocolError::FrameTooLarge);
    }

    match kind {
        FrameKind::Manifest => {
            TransferManifest::from_bytes(body)?;
        }

        FrameKind::FileChunk => {
            parse_chunk(body)?;
        }

        FrameKind::FileComplete => {
            if body.len() != 64 {
                return Err(ProtocolError::InvalidLength);
            }

            parse_id(&body[0..16])?;

            parse_id(&body[16..32])?;
        }

        FrameKind::FileAck => {
            if body.len() != 32 {
                return Err(ProtocolError::InvalidLength);
            }

            parse_id(&body[0..16])?;

            parse_id(&body[16..32])?;
        }

        FrameKind::Accept
        | FrameKind::Reject
        | FrameKind::Cancel
        | FrameKind::TransferComplete
        | FrameKind::TransferAck => {
            if body.len() != 16 {
                return Err(ProtocolError::InvalidLength);
            }

            parse_id(body)?;
        }
    }

    Ok(())
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    use crate::protocol::manifest::FileEntry;

    // TEST 1: Manifest encoding and decoding.
    #[test]
    fn manifest_frame_round_trip() {
        let manifest = TransferManifest::new(vec![
            FileEntry::new("backup.zip", 1_000_000_000_000).unwrap()
        ])
        .unwrap();

        let frame = Frame::manifest(&manifest).unwrap();

        let decoded = Frame::decode(&frame.encode()).unwrap();

        assert_eq!(decoded.read_manifest().unwrap(), manifest,);

        assert_eq!(decoded.kind(), FrameKind::Manifest,);
    }

    // TEST 2: Transfer control messages.
    #[test]
    fn transfer_control_round_trip() {
        let id = Uuid::new_v4();

        for kind in [
            FrameKind::Accept,
            FrameKind::Reject,
            FrameKind::Cancel,
            FrameKind::TransferComplete,
            FrameKind::TransferAck,
        ] {
            let frame = Frame::transfer_control(kind, id).unwrap();

            let decoded = Frame::decode(&frame.encode()).unwrap();

            assert_eq!(decoded.kind(), kind);

            assert_eq!(decoded.read_transfer_id().unwrap(), id,);
        }

        assert!(Frame::transfer_control(FrameKind::Accept, Uuid::nil(),).is_err());
    }

    // TEST 3: Maximum chunk size.
    #[test]
    fn maximum_chunk_round_trip() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let data = vec![42_u8; MAX_CHUNK_BYTES];

        let offset = 1_000_000_000_000_u64;

        let frame = Frame::file_chunk(transfer_id, file_id, offset, &data).unwrap();

        let decoded = Frame::decode(&frame.encode()).unwrap();

        let chunk = decoded.read_chunk().unwrap();

        assert_eq!(chunk.transfer_id, transfer_id);

        assert_eq!(chunk.file_id, file_id);

        assert_eq!(chunk.offset, offset);

        assert_eq!(chunk.data, data.as_slice());

        assert!(chunk.validate_range(offset + data.len() as u64).is_ok());
    }

    // TEST 4: Invalid chunk sizes and offsets.
    #[test]
    fn rejects_invalid_chunks() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        assert!(Frame::file_chunk(transfer_id, file_id, 0, &[],).is_err());

        let too_large = vec![0_u8; MAX_CHUNK_BYTES + 1];

        assert!(Frame::file_chunk(transfer_id, file_id, 0, &too_large,).is_err());

        assert!(Frame::file_chunk(transfer_id, file_id, u64::MAX, &[1],).is_err());

        let frame = Frame::file_chunk(transfer_id, file_id, 90, &[1; 20]).unwrap();

        assert!(frame.read_chunk().unwrap().validate_range(100).is_err());
    }

    // TEST 5: Invalid protocol headers.
    #[test]
    fn rejects_invalid_headers() {
        let frame = Frame::transfer_control(FrameKind::Accept, Uuid::new_v4()).unwrap();

        let mut invalid_magic = frame.encode();

        invalid_magic[0] = 0;

        assert_eq!(
            Frame::decode(&invalid_magic),
            Err(ProtocolError::InvalidMagic),
        );

        let mut invalid_version = frame.encode();

        invalid_version[4..6].copy_from_slice(&999_u16.to_be_bytes());

        assert_eq!(
            Frame::decode(&invalid_version),
            Err(ProtocolError::UnsupportedVersion(999)),
        );

        let mut invalid_type = frame.encode();

        invalid_type[6] = 255;

        assert_eq!(
            Frame::decode(&invalid_type),
            Err(ProtocolError::UnknownFrameKind(255)),
        );
    }

    // TEST 6: Incorrect frame lengths.
    #[test]
    fn rejects_invalid_lengths() {
        let frame = Frame::transfer_control(FrameKind::Accept, Uuid::new_v4()).unwrap();

        let mut truncated = frame.encode();

        truncated.pop();

        assert_eq!(Frame::decode(&truncated), Err(ProtocolError::InvalidLength),);

        let mut extra = frame.encode();

        extra.push(0);

        assert_eq!(Frame::decode(&extra), Err(ProtocolError::InvalidLength),);

        let mut oversized = frame.encode();

        oversized[7..11].copy_from_slice(&u32::MAX.to_be_bytes());

        assert_eq!(Frame::decode(&oversized), Err(ProtocolError::FrameTooLarge),);
    }

    // TEST 7: Invalid message bodies.
    #[test]
    fn rejects_invalid_message_bodies() {
        assert!(Frame::new(FrameKind::FileChunk, vec![0_u8; 41],).is_err());

        assert!(Frame::new(FrameKind::Manifest, b"invalid json".to_vec(),).is_err());

        assert!(Frame::new(FrameKind::FileComplete, vec![0_u8; 10],).is_err());
    }

    // TEST 8: File completion and acknowledgement.
    #[test]
    fn completion_and_ack_round_trip() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let digest = [99_u8; 32];

        let completed = Frame::file_complete(transfer_id, file_id, digest).unwrap();

        let decoded = Frame::decode(&completed.encode()).unwrap();

        assert_eq!(
            decoded.read_file_complete().unwrap(),
            (transfer_id, file_id, digest),
        );

        let ack = Frame::file_ack(transfer_id, file_id).unwrap();

        let decoded_ack = Frame::decode(&ack.encode()).unwrap();

        assert_eq!(decoded_ack.read_file_ack().unwrap(), (transfer_id, file_id),);
    }
}
