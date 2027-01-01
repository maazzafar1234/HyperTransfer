//! HyperTransfer protocol definitions.
//! Shared by online and offline transfer engines.

pub mod frame;
pub mod manifest;

use std::fmt;

// ==========================================
// PROTOCOL CONFIGURATION
// ==========================================

pub const PROTOCOL_VERSION: u16 = 1;

pub const PROTOCOL_MAGIC: [u8; 4] = *b"HTR1";

// ==========================================
// ENCRYPTED RECORD LIMITS
// ==========================================

// Maximum Noise ciphertext record size.
pub const MAX_ENCRYPTED_RECORD_BYTES: usize = 65_535;

// Authentication tag size.
pub const AEAD_TAG_BYTES: usize = 16;

// Maximum plaintext inside an encrypted record.
pub const MAX_PLAINTEXT_RECORD_BYTES: usize = MAX_ENCRYPTED_RECORD_BYTES - AEAD_TAG_BYTES;

// ==========================================
// FRAME CONFIGURATION
// ==========================================

// Magic:       4 bytes
// Version:     2 bytes
// Message type: 1 byte
// Body length: 4 bytes
pub const FRAME_HEADER_BYTES: usize = 11;

pub const MAX_FRAME_BODY_BYTES: usize = MAX_PLAINTEXT_RECORD_BYTES - FRAME_HEADER_BYTES;

// ==========================================
// FILE CHUNK CONFIGURATION
// ==========================================

// Maximum file data per protocol chunk.
pub const MAX_CHUNK_BYTES: usize = 60 * 1024;

// Transfer UUID: 16 bytes
// File UUID:     16 bytes
// File offset:    8 bytes
pub const CHUNK_HEADER_BYTES: usize = 40;

// ==========================================
// MANIFEST CONFIGURATION
// ==========================================

pub const MAX_MANIFEST_BYTES: usize = 60 * 1024;

pub const MAX_FILES_PER_MANIFEST: usize = 256;

pub const MAX_FILE_NAME_BYTES: usize = 255;

// ==========================================
// MESSAGE TYPES
// ==========================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    Manifest = 1,

    Accept = 2,

    Reject = 3,

    FileChunk = 4,

    FileComplete = 5,

    FileAck = 6,

    TransferComplete = 7,

    TransferAck = 8,

    Cancel = 9,
}

// Convert incoming byte into a valid message type.
impl TryFrom<u8> for FrameKind {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Manifest),

            2 => Ok(Self::Accept),

            3 => Ok(Self::Reject),

            4 => Ok(Self::FileChunk),

            5 => Ok(Self::FileComplete),

            6 => Ok(Self::FileAck),

            7 => Ok(Self::TransferComplete),

            8 => Ok(Self::TransferAck),

            9 => Ok(Self::Cancel),

            _ => Err(ProtocolError::UnknownFrameKind(value)),
        }
    }
}

// ==========================================
// PROTOCOL ERRORS
// ==========================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidMagic,

    UnsupportedVersion(u16),

    UnknownFrameKind(u8),

    FrameTooLarge,

    InvalidLength,

    InvalidFrame(&'static str),

    InvalidManifest(&'static str),
}

// Human-readable protocol error messages.
impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => {
                write!(f, "Invalid HyperTransfer protocol signature")
            }

            Self::UnsupportedVersion(version) => {
                write!(f, "Unsupported protocol version: {}", version)
            }

            Self::UnknownFrameKind(kind) => {
                write!(f, "Unknown protocol message type: {}", kind)
            }

            Self::FrameTooLarge => {
                write!(f, "Protocol frame exceeds maximum allowed size")
            }

            Self::InvalidLength => {
                write!(f, "Invalid protocol frame length")
            }

            Self::InvalidFrame(message) => {
                write!(f, "Invalid frame: {}", message)
            }

            Self::InvalidManifest(message) => {
                write!(f, "Invalid manifest: {}", message)
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

// ==========================================
// VERSION VALIDATION
// ==========================================

pub fn validate_version(version: u16) -> Result<(), ProtocolError> {
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion(version));
    }

    Ok(())
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn protocol_version_validation() {
        assert!(validate_version(PROTOCOL_VERSION).is_ok());

        assert_eq!(
            validate_version(999),
            Err(ProtocolError::UnsupportedVersion(999))
        );
    }

    #[test]
    fn message_types_are_validated() {
        assert_eq!(FrameKind::try_from(1), Ok(FrameKind::Manifest));

        assert_eq!(FrameKind::try_from(4), Ok(FrameKind::FileChunk));

        assert_eq!(
            FrameKind::try_from(255),
            Err(ProtocolError::UnknownFrameKind(255))
        );
    }

    #[test]
    fn protocol_frames_fit_encrypted_records() {
        assert!(
            FRAME_HEADER_BYTES + CHUNK_HEADER_BYTES + MAX_CHUNK_BYTES <= MAX_PLAINTEXT_RECORD_BYTES
        );

        assert!(MAX_MANIFEST_BYTES <= MAX_FRAME_BODY_BYTES);

        assert_eq!(
            MAX_PLAINTEXT_RECORD_BYTES + AEAD_TAG_BYTES,
            MAX_ENCRYPTED_RECORD_BYTES
        );
    }
}
