//! HyperTransfer security layer.
//!
//! Provides device authentication, encrypted sessions,
//! safe destination paths and file integrity verification.

pub mod identity;
pub mod integrity;
pub mod paths;
pub mod session;

use std::fmt;
use std::io;

use crate::protocol::ProtocolError;

// ==========================================
// CRYPTOGRAPHIC CONFIGURATION
// ==========================================

// Noise Protocol with:
// XX handshake pattern
// Curve25519 key agreement
// ChaCha20-Poly1305 authenticated encryption
// BLAKE2s handshake hashing

pub const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

// Bind the handshake to HyperTransfer protocol version 1.
pub const NOISE_PROLOGUE: &[u8] = b"HyperTransfer/v1";

// ==========================================
// SECURITY LIMITS
// ==========================================

// Curve25519 key size.
pub const NOISE_KEY_BYTES: usize = 32;

// Device fingerprint size.
pub const FINGERPRINT_BYTES: usize = 32;

// BLAKE3 file integrity digest size.
pub const DIGEST_BYTES: usize = 32;

// Maximum handshake message accepted by HyperTransfer.
pub const MAX_HANDSHAKE_MESSAGE_BYTES: usize = 1024;

// ==========================================
// SECURITY ERROR TYPES
// ==========================================

#[derive(Debug)]
pub enum SecurityError {
    InvalidPath(&'static str),

    InvalidIdentity(&'static str),

    PeerIdentityMismatch,

    InvalidHandshake(&'static str),

    HandshakeIncomplete,

    InvalidRecord(&'static str),

    SessionClosed,

    IntegrityMismatch,

    SizeMismatch { expected: u64, actual: u64 },

    ByteCountOverflow,

    Crypto,

    Io(io::Error),

    Protocol(ProtocolError),
}

// ==========================================
// SECURITY RESULT TYPE
// ==========================================

pub type SecurityResult<T> = Result<T, SecurityError>;

// ==========================================
// HUMAN-READABLE SECURITY ERRORS
// ==========================================

impl fmt::Display for SecurityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath(message) => {
                write!(f, "Invalid destination path: {}", message)
            }

            Self::InvalidIdentity(message) => {
                write!(f, "Invalid device identity: {}", message)
            }

            Self::PeerIdentityMismatch => {
                write!(f, "Remote device identity verification failed")
            }

            Self::InvalidHandshake(message) => {
                write!(f, "Invalid secure handshake: {}", message)
            }

            Self::HandshakeIncomplete => {
                write!(f, "Secure handshake has not completed")
            }

            Self::InvalidRecord(message) => {
                write!(f, "Invalid encrypted record: {}", message)
            }

            Self::SessionClosed => {
                write!(f, "Encrypted session is closed")
            }

            Self::IntegrityMismatch => {
                write!(f, "File integrity verification failed")
            }

            Self::SizeMismatch { expected, actual } => {
                write!(
                    f,
                    "File size mismatch: expected {} bytes, received {} bytes",
                    expected, actual
                )
            }

            Self::ByteCountOverflow => {
                write!(f, "Security byte count overflow")
            }

            Self::Crypto => {
                write!(f, "Cryptographic operation failed")
            }

            Self::Io(_) => {
                write!(f, "Local filesystem operation failed")
            }

            Self::Protocol(error) => {
                write!(f, "Transfer protocol error: {}", error)
            }
        }
    }
}

// ==========================================
// STANDARD ERROR IMPLEMENTATION
// ==========================================

impl std::error::Error for SecurityError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),

            Self::Protocol(error) => Some(error),

            _ => None,
        }
    }
}

// ==========================================
// NOISE ERROR CONVERSION
// ==========================================

impl From<snow::Error> for SecurityError {
    fn from(_error: snow::Error) -> Self {
        // Avoid exposing detailed cryptographic
        // failure information to untrusted peers.

        Self::Crypto
    }
}

// ==========================================
// FILESYSTEM ERROR CONVERSION
// ==========================================

impl From<io::Error> for SecurityError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

// ==========================================
// PROTOCOL ERROR CONVERSION
// ==========================================

impl From<ProtocolError> for SecurityError {
    fn from(error: ProtocolError) -> Self {
        Self::Protocol(error)
    }
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // TEST 1: Cryptographic configuration.
    #[test]
    fn security_configuration_is_valid() {
        let pattern = NOISE_PATTERN.parse::<snow::params::NoiseParams>();

        assert!(pattern.is_ok());

        assert_eq!(NOISE_KEY_BYTES, 32);

        assert_eq!(FINGERPRINT_BYTES, 32);

        assert_eq!(DIGEST_BYTES, 32);

        assert_eq!(NOISE_PROLOGUE, b"HyperTransfer/v1");

        assert!(MAX_HANDSHAKE_MESSAGE_BYTES <= crate::protocol::MAX_ENCRYPTED_RECORD_BYTES);
    }

    // TEST 2: Security error handling.
    #[test]
    fn security_errors_are_readable() {
        let error = SecurityError::PeerIdentityMismatch;

        assert_eq!(
            error.to_string(),
            "Remote device identity verification failed",
        );

        let size_error = SecurityError::SizeMismatch {
            expected: 100,

            actual: 50,
        };

        assert_eq!(
            size_error.to_string(),
            "File size mismatch: expected 100 bytes, received 50 bytes",
        );
    }

    // TEST 3: Error conversion.
    #[test]
    fn protocol_and_io_errors_are_converted() {
        let protocol_error = ProtocolError::InvalidMagic;

        let security_error = SecurityError::from(protocol_error);

        assert!(matches!(
            security_error,
            SecurityError::Protocol(ProtocolError::InvalidMagic)
        ));

        let io_error = io::Error::new(io::ErrorKind::PermissionDenied, "Permission denied");

        let converted = SecurityError::from(io_error);

        assert!(matches!(converted, SecurityError::Io(_)));
    }
}
