//! HyperTransfer offline file transfer engine.
//!
//! Provides authenticated TCP streaming, bounded-memory
//! file transfer, integrity verification, progress
//! tracking and cancellation.

pub mod destination;
pub mod progress;
pub mod receiver;
pub mod sender;
pub mod source;
pub mod state;
pub mod transport;

use std::fmt;
use std::io;
use std::time::Duration;

use crate::discovery::DiscoveryError;
use crate::protocol::ProtocolError;
use crate::security::SecurityError;

// ============================================================
// TRANSFER CONFIGURATION
// ============================================================

// Reuse the existing protocol chunk size.
pub const TRANSFER_CHUNK_BYTES: usize = crate::protocol::MAX_CHUNK_BYTES;

// Maximum encrypted record accepted by the engine.
pub const TRANSFER_RECORD_BYTES: usize = crate::protocol::MAX_ENCRYPTED_RECORD_BYTES;

// ============================================================
// CONNECTION TIMEOUTS
// ============================================================

// Maximum time to establish a TCP connection.
pub const TRANSFER_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

// Maximum duration of an authentication handshake.
pub const TRANSFER_AUTH_TIMEOUT: Duration = Duration::from_secs(15);

// Maximum waiting time for an incoming connection.
pub const TRANSFER_LISTEN_TIMEOUT: Duration = Duration::from_secs(60);

// Maximum duration for an individual encrypted record.
pub const TRANSFER_RECORD_TIMEOUT: Duration = Duration::from_secs(30);

// Maximum waiting time for an acknowledgement.
pub const TRANSFER_ACK_TIMEOUT: Duration = Duration::from_secs(120);

// ============================================================
// CANCELLATION AND PROGRESS
// ============================================================

// Short socket timeout allows the engine to
// periodically check cancellation requests.
pub const TRANSFER_IO_POLL_TIMEOUT: Duration = Duration::from_millis(250);

// Listener polling interval.
pub const TRANSFER_LISTENER_POLL_INTERVAL: Duration = Duration::from_millis(100);

// Frequency of progress status updates.
pub const TRANSFER_PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

// ============================================================
// PERFORMANCE TARGET
// ============================================================

// The target is informational.
//
// It must never interrupt an otherwise valid transfer
// simply because the physical network cannot finish
// within the desired duration.
pub const TRANSFER_TARGET_SECONDS: u64 = 15 * 60;

// ============================================================
// TRANSFER ERROR TYPES
// ============================================================

#[derive(Debug)]
pub enum TransferError {
    // Source files are invalid or unavailable.
    InvalidSelection(&'static str),

    // Destination directory or filename is invalid.
    InvalidDestination(&'static str),

    // The current transfer state is invalid.
    InvalidState(&'static str),

    // File metadata changed after preparation.
    FileChanged,

    // Destination file already exists.
    DestinationExists,

    // Received an unexpected protocol message.
    UnexpectedFrame(&'static str),

    // Invalid network record.
    InvalidRecord(&'static str),

    // Receiver rejected the transfer.
    PeerRejected,

    // Transfer cancelled locally or by the peer.
    Cancelled,

    // Network operation exceeded its deadline.
    Timeout,

    // Combined byte count overflow.
    ByteCountOverflow,

    // Another transfer is already running.
    Busy,

    // No active transfer exists.
    NotRunning,

    // Shared application state is unavailable.
    StateUnavailable,

    // Standard filesystem or network error.
    Io(io::Error),

    // Transfer protocol error.
    Protocol(ProtocolError),

    // Device authentication or encryption error.
    Security(SecurityError),

    // Local discovery or network validation error.
    Discovery(DiscoveryError),
}

// ============================================================
// RESULT TYPE
// ============================================================

pub type TransferResult<T> = Result<T, TransferError>;

// ============================================================
// HUMAN-READABLE ERROR MESSAGES
// ============================================================

impl fmt::Display for TransferError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSelection(message) => {
                write!(formatter, "Invalid file selection: {}", message)
            }

            Self::InvalidDestination(message) => {
                write!(formatter, "Invalid destination: {}", message)
            }

            Self::InvalidState(message) => {
                write!(formatter, "Invalid transfer state: {}", message)
            }

            Self::FileChanged => {
                write!(formatter, "Source file changed during transfer")
            }

            Self::DestinationExists => {
                write!(formatter, "Destination file already exists")
            }

            Self::UnexpectedFrame(message) => {
                write!(formatter, "Unexpected transfer frame: {}", message)
            }

            Self::InvalidRecord(message) => {
                write!(formatter, "Invalid encrypted record: {}", message)
            }

            Self::PeerRejected => {
                write!(formatter, "The receiver rejected the transfer")
            }

            Self::Cancelled => {
                write!(formatter, "Transfer cancelled")
            }

            Self::Timeout => {
                write!(formatter, "Transfer network operation timed out")
            }

            Self::ByteCountOverflow => {
                write!(formatter, "Transfer byte count overflow")
            }

            Self::Busy => {
                write!(formatter, "Another transfer is already running")
            }

            Self::NotRunning => {
                write!(formatter, "No active transfer found")
            }

            Self::StateUnavailable => {
                write!(formatter, "Transfer state is unavailable")
            }

            Self::Io(error) => {
                write!(formatter, "Transfer I/O error: {}", error)
            }

            Self::Protocol(error) => {
                write!(formatter, "Transfer protocol error: {}", error)
            }

            Self::Security(error) => {
                write!(formatter, "Transfer security error: {}", error)
            }

            Self::Discovery(error) => {
                write!(formatter, "Transfer network error: {}", error)
            }
        }
    }
}

// ============================================================
// STANDARD ERROR IMPLEMENTATION
// ============================================================

impl std::error::Error for TransferError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),

            Self::Protocol(error) => Some(error),

            Self::Security(error) => Some(error),

            Self::Discovery(error) => Some(error),

            _ => None,
        }
    }
}

// ============================================================
// ERROR CONVERSIONS
// ============================================================

impl From<io::Error> for TransferError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<ProtocolError> for TransferError {
    fn from(error: ProtocolError) -> Self {
        Self::Protocol(error)
    }
}

impl From<SecurityError> for TransferError {
    fn from(error: SecurityError) -> Self {
        Self::Security(error)
    }
}

impl From<DiscoveryError> for TransferError {
    fn from(error: DiscoveryError) -> Self {
        Self::Discovery(error)
    }
}

// ============================================================
// CONFIGURATION UNIT TESTS
// ============================================================

#[cfg(test)]
mod configuration_tests {

    use super::*;

    #[test]
    fn transfer_chunk_fits_protocol_record() {
        assert_eq!(TRANSFER_CHUNK_BYTES, 60 * 1024);

        assert!(
            TRANSFER_CHUNK_BYTES
                + crate::protocol::CHUNK_HEADER_BYTES
                + crate::protocol::FRAME_HEADER_BYTES
                + crate::protocol::AEAD_TAG_BYTES
                <= TRANSFER_RECORD_BYTES
        );
    }

    #[test]
    fn transfer_configuration_has_valid_timeouts() {
        assert!(TRANSFER_CONNECT_TIMEOUT < TRANSFER_AUTH_TIMEOUT);

        assert!(TRANSFER_IO_POLL_TIMEOUT < TRANSFER_RECORD_TIMEOUT);

        assert!(TRANSFER_LISTENER_POLL_INTERVAL < TRANSFER_LISTEN_TIMEOUT);

        assert!(TRANSFER_PROGRESS_INTERVAL < TRANSFER_RECORD_TIMEOUT);
    }

    #[test]
    fn transfer_target_is_fifteen_minutes() {
        assert_eq!(TRANSFER_TARGET_SECONDS, 900);
    }

    #[test]
    fn transfer_errors_are_readable() {
        assert_eq!(TransferError::Cancelled.to_string(), "Transfer cancelled");

        assert_eq!(
            TransferError::DestinationExists.to_string(),
            "Destination file already exists"
        );
    }

    #[test]
    fn io_errors_convert_to_transfer_errors() {
        let error = io::Error::new(io::ErrorKind::PermissionDenied, "Permission denied");

        let converted = TransferError::from(error);

        assert!(matches!(converted, TransferError::Io(_)));
    }
}

// End-to-end transfer tests will be implemented here.
#[cfg(test)]
mod tests;
