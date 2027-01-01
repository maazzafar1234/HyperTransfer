//! HyperTransfer offline device discovery.
//!
//! Provides local network detection, mDNS service
//! discovery and authenticated offline pairing.

pub mod mdns;
pub mod network;
pub mod pairing;
pub mod peer;

use std::fmt;
use std::io;
use std::time::Duration;

use crate::security::SecurityError;

// ==========================================
// mDNS SERVICE CONFIGURATION
// ==========================================

// HyperTransfer local network service identifier.
pub const DISCOVERY_SERVICE_TYPE: &str = "_hypertransfer._tcp.local.";

// Default device display name.
pub const DEFAULT_DEVICE_NAME: &str = "HyperTransfer";

// ==========================================
// SERVICE METADATA KEYS
// ==========================================

pub const TXT_VERSION_KEY: &str = "version";

pub const TXT_NAME_KEY: &str = "name";

pub const TXT_FINGERPRINT_KEY: &str = "fingerprint";

// ==========================================
// DISCOVERY LIMITS
// ==========================================

// Maximum discovered peers returned in one scan.
pub const MAX_DISCOVERED_PEERS: usize = 128;

// Maximum addresses retained for each device.
pub const MAX_PEER_ADDRESSES: usize = 8;

// Maximum device display name length.
pub const MAX_DEVICE_NAME_BYTES: usize = 48;

// ==========================================
// DISCOVERY TIMEOUTS
// ==========================================

// Duration of a normal mDNS discovery scan.
pub const DISCOVERY_SCAN_TIMEOUT: Duration = Duration::from_secs(3);

// Polling interval for network operations.
pub const NETWORK_POLL_INTERVAL: Duration = Duration::from_millis(100);

// ==========================================
// PAIRING CONFIGURATION
// ==========================================

// Port zero allows the operating system to assign
// an available TCP port automatically.
pub const PAIRING_BIND_PORT: u16 = 0;

// Maximum connection establishment time.
pub const PAIRING_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

// Individual socket I/O timeout.
pub const PAIRING_IO_TIMEOUT: Duration = Duration::from_secs(5);

// Maximum authenticated handshake duration.
pub const PAIRING_SESSION_TIMEOUT: Duration = Duration::from_secs(15);

// Duration for which a receiver accepts
// incoming pairing attempts.
pub const PAIRING_LISTEN_TIMEOUT: Duration = Duration::from_secs(60);

// ==========================================
// DISCOVERY ERROR TYPES
// ==========================================

#[derive(Debug)]
pub enum DiscoveryError {
    InvalidDevice(&'static str),

    InvalidAddress(&'static str),

    InvalidAdvertisement(&'static str),

    InvalidPairing(&'static str),

    NoLocalAddress,

    NotOnLocalNetwork,

    PeerLimitReached,

    Busy,

    NotRunning,

    Timeout,

    PairingRejected,

    StateUnavailable,

    Io(io::Error),

    Mdns(String),

    Security(SecurityError),
}

// ==========================================
// DISCOVERY RESULT TYPE
// ==========================================

pub type DiscoveryResult<T> = Result<T, DiscoveryError>;

// ==========================================
// HUMAN-READABLE DISCOVERY ERRORS
// ==========================================

impl fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDevice(message) => {
                write!(f, "Invalid device: {}", message)
            }

            Self::InvalidAddress(message) => {
                write!(f, "Invalid network address: {}", message)
            }

            Self::InvalidAdvertisement(message) => {
                write!(f, "Invalid device advertisement: {}", message)
            }

            Self::InvalidPairing(message) => {
                write!(f, "Invalid pairing request: {}", message)
            }

            Self::NoLocalAddress => {
                write!(f, "No supported local network address found")
            }

            Self::NotOnLocalNetwork => {
                write!(f, "Device is not on a supported local network")
            }

            Self::PeerLimitReached => {
                write!(f, "Maximum discovered device count reached")
            }

            Self::Busy => {
                write!(f, "A discovery or pairing operation is already running")
            }

            Self::NotRunning => {
                write!(f, "Discovery or pairing is not running")
            }

            Self::Timeout => {
                write!(f, "Network operation timed out")
            }

            Self::PairingRejected => {
                write!(f, "Device pairing was rejected")
            }

            Self::StateUnavailable => {
                write!(f, "Local discovery state is unavailable")
            }

            Self::Io(error) => {
                write!(f, "Network I/O error: {}", error)
            }

            Self::Mdns(message) => {
                write!(f, "mDNS discovery failed: {}", message)
            }

            Self::Security(error) => {
                write!(f, "Device security verification failed: {}", error)
            }
        }
    }
}

// ==========================================
// STANDARD ERROR IMPLEMENTATION
// ==========================================

impl std::error::Error for DiscoveryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),

            Self::Security(error) => Some(error),

            _ => None,
        }
    }
}

// ==========================================
// IO ERROR CONVERSION
// ==========================================

impl From<io::Error> for DiscoveryError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Self::Timeout,

            _ => Self::Io(error),
        }
    }
}

// ==========================================
// mDNS ERROR CONVERSION
// ==========================================

impl From<mdns_sd::Error> for DiscoveryError {
    fn from(error: mdns_sd::Error) -> Self {
        Self::Mdns(error.to_string())
    }
}

// ==========================================
// SECURITY ERROR CONVERSION
// ==========================================

impl From<SecurityError> for DiscoveryError {
    fn from(error: SecurityError) -> Self {
        Self::Security(error)
    }
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // TEST 1: Verify discovery configuration.
    #[test]
    fn discovery_configuration_is_valid() {
        assert_eq!(DISCOVERY_SERVICE_TYPE, "_hypertransfer._tcp.local.",);

        let service_label = DISCOVERY_SERVICE_TYPE
            .split('.')
            .next()
            .unwrap()
            .trim_start_matches('_');

        assert!(service_label.len() <= 15);

        assert!(MAX_DISCOVERED_PEERS > 0);

        assert!(MAX_PEER_ADDRESSES > 0);

        assert!(DEFAULT_DEVICE_NAME.len() <= MAX_DEVICE_NAME_BYTES);

        assert_eq!(PAIRING_BIND_PORT, 0);
    }

    // TEST 2: Verify timeout configuration.
    #[test]
    fn discovery_timeouts_are_valid() {
        assert!(DISCOVERY_SCAN_TIMEOUT > NETWORK_POLL_INTERVAL);

        assert!(PAIRING_SESSION_TIMEOUT >= PAIRING_CONNECT_TIMEOUT);

        assert!(PAIRING_SESSION_TIMEOUT >= PAIRING_IO_TIMEOUT);

        assert!(PAIRING_LISTEN_TIMEOUT > PAIRING_SESSION_TIMEOUT);
    }

    // TEST 3: Verify error conversion.
    #[test]
    fn network_and_security_errors_are_converted() {
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "Connection timed out");

        assert!(matches!(
            DiscoveryError::from(timeout),
            DiscoveryError::Timeout
        ));

        let security_error = SecurityError::PeerIdentityMismatch;

        assert!(matches!(
            DiscoveryError::from(security_error),
            DiscoveryError::Security(SecurityError::PeerIdentityMismatch)
        ));
    }
}
