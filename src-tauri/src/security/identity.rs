//! Cryptographic device identity and fingerprint verification.

use std::fmt;
use std::str::FromStr;

use snow::{params::NoiseParams, Builder};

use zeroize::Zeroizing;

use super::{SecurityError, SecurityResult, FINGERPRINT_BYTES, NOISE_KEY_BYTES, NOISE_PATTERN};

// ==========================================
// DEVICE FINGERPRINT CONFIGURATION
// ==========================================

const FINGERPRINT_DOMAIN: &[u8] = b"HyperTransfer/v1/device-fingerprint\0";

// ==========================================
// DEVICE FINGERPRINT
// ==========================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceFingerprint {
    bytes: [u8; FINGERPRINT_BYTES],
}

// ==========================================
// FINGERPRINT IMPLEMENTATION
// ==========================================

impl DeviceFingerprint {
    // Generate fingerprint from a public key.
    pub fn from_public_key(public_key: &[u8]) -> SecurityResult<Self> {
        validate_public_key(public_key)?;

        let mut hasher = blake3::Hasher::new();

        // Domain separation for device fingerprints.
        hasher.update(FINGERPRINT_DOMAIN);

        hasher.update(public_key);

        let hash = hasher.finalize();

        Ok(Self {
            bytes: *hash.as_bytes(),
        })
    }

    // Return the raw fingerprint bytes.
    pub fn as_bytes(&self) -> &[u8; FINGERPRINT_BYTES] {
        &self.bytes
    }

    // Verify an observed public key against an
    // independently trusted fingerprint.
    pub fn verify_public_key(&self, public_key: &[u8]) -> SecurityResult<()> {
        let actual = Self::from_public_key(public_key)?;

        if *self != actual {
            return Err(SecurityError::PeerIdentityMismatch);
        }

        Ok(())
    }
}

// ==========================================
// FINGERPRINT DISPLAY
// ==========================================

impl fmt::Display for DeviceFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.bytes {
            write!(f, "{:02x}", byte)?;
        }

        Ok(())
    }
}

// ==========================================
// FINGERPRINT PARSING
// ==========================================

impl FromStr for DeviceFingerprint {
    type Err = SecurityError;

    fn from_str(encoded: &str) -> SecurityResult<Self> {
        // A 32-byte fingerprint must contain
        // exactly 64 hexadecimal characters.
        if encoded.len() != FINGERPRINT_BYTES * 2 || !encoded.is_ascii() {
            return Err(SecurityError::InvalidIdentity(
                "Invalid fingerprint length or encoding",
            ));
        }

        let mut bytes = [0_u8; FINGERPRINT_BYTES];

        for (index, pair) in encoded.as_bytes().chunks_exact(2).enumerate() {
            let high = decode_hex_digit(pair[0])?;

            let low = decode_hex_digit(pair[1])?;

            bytes[index] = (high << 4) | low;
        }

        Ok(Self { bytes })
    }
}

// ==========================================
// HEXADECIMAL DECODER
// ==========================================

fn decode_hex_digit(value: u8) -> SecurityResult<u8> {
    match value {
        b'0'..=b'9' => Ok(value - b'0'),

        b'a'..=b'f' => Ok(value - b'a' + 10),

        b'A'..=b'F' => Ok(value - b'A' + 10),

        _ => Err(SecurityError::InvalidIdentity(
            "Fingerprint contains invalid hexadecimal characters",
        )),
    }
}

// ==========================================
// DEVICE IDENTITY STRUCTURE
// ==========================================

// Do not derive Debug, Clone or Serialize.
// The private key must remain inside Rust.

pub struct DeviceIdentity {
    private_key: Zeroizing<Vec<u8>>,

    public_key: [u8; NOISE_KEY_BYTES],

    fingerprint: DeviceFingerprint,
}

// ==========================================
// DEVICE IDENTITY IMPLEMENTATION
// ==========================================

impl DeviceIdentity {
    // Generate a new cryptographic identity.
    pub fn generate() -> SecurityResult<Self> {
        let params: NoiseParams = NOISE_PATTERN.parse()?;

        let builder = Builder::new(params);

        // Generate a cryptographically secure key pair.
        let mut keypair = builder.generate_keypair()?;

        // Move private key ownership into a protected
        // buffer that is zeroized when dropped.
        let private_key = Zeroizing::new(std::mem::take(&mut keypair.private));

        // Validate generated private key length.
        if private_key.len() != NOISE_KEY_BYTES {
            return Err(SecurityError::InvalidIdentity(
                "Invalid generated private key length",
            ));
        }

        validate_public_key(&keypair.public)?;

        // Copy the public key into a fixed-size array.
        let mut public_key = [0_u8; NOISE_KEY_BYTES];

        public_key.copy_from_slice(&keypair.public);

        let fingerprint = DeviceFingerprint::from_public_key(&public_key)?;

        Ok(Self {
            private_key,

            public_key,

            fingerprint,
        })
    }

    // ==========================================
    // PUBLIC KEY ACCESS
    // ==========================================

    pub fn public_key(&self) -> &[u8; NOISE_KEY_BYTES] {
        &self.public_key
    }

    // ==========================================
    // DEVICE FINGERPRINT ACCESS
    // ==========================================

    pub fn fingerprint(&self) -> DeviceFingerprint {
        self.fingerprint
    }

    // ==========================================
    // RESTRICTED PRIVATE KEY ACCESS
    // ==========================================

    // Accessible only inside the security module.
    // Used by the secure handshake implementation.
    pub(super) fn private_key(&self) -> &[u8] {
        self.private_key.as_slice()
    }
}

// ==========================================
// PUBLIC KEY VALIDATION
// ==========================================

fn validate_public_key(public_key: &[u8]) -> SecurityResult<()> {
    if public_key.len() != NOISE_KEY_BYTES {
        return Err(SecurityError::InvalidIdentity("Invalid public key length"));
    }

    // Reject an obviously invalid all-zero key.
    if public_key.iter().all(|byte| *byte == 0) {
        return Err(SecurityError::InvalidIdentity(
            "Public key cannot be all zeroes",
        ));
    }

    // Full cryptographic verification occurs
    // during the Noise handshake.

    Ok(())
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // TEST 1: Generate a valid cryptographic identity.
    #[test]
    fn generates_valid_device_identity() {
        let identity = DeviceIdentity::generate().unwrap();

        assert_eq!(identity.public_key().len(), NOISE_KEY_BYTES,);

        assert_eq!(identity.private_key().len(), NOISE_KEY_BYTES,);

        assert_eq!(identity.fingerprint().as_bytes().len(), FINGERPRINT_BYTES,);

        assert!(identity
            .fingerprint()
            .verify_public_key(identity.public_key())
            .is_ok());
    }

    // TEST 2: Different devices generate
    // different identities.
    #[test]
    fn device_identities_are_unique() {
        let first = DeviceIdentity::generate().unwrap();

        let second = DeviceIdentity::generate().unwrap();

        assert_ne!(first.public_key(), second.public_key(),);

        assert_ne!(first.fingerprint(), second.fingerprint(),);
    }

    // TEST 3: Fingerprint encoding and decoding.
    #[test]
    fn fingerprint_round_trip() {
        let identity = DeviceIdentity::generate().unwrap();

        let fingerprint = identity.fingerprint();

        let encoded = fingerprint.to_string();

        assert_eq!(encoded.len(), 64);

        let decoded: DeviceFingerprint = encoded.parse().unwrap();

        assert_eq!(fingerprint, decoded);

        // Uppercase hexadecimal must also work.
        let uppercase = encoded.to_uppercase();

        let decoded_uppercase: DeviceFingerprint = uppercase.parse().unwrap();

        assert_eq!(fingerprint, decoded_uppercase,);
    }

    // TEST 4: Reject invalid fingerprint strings.
    #[test]
    fn rejects_invalid_fingerprints() {
        assert!("".parse::<DeviceFingerprint>().is_err());

        assert!("abcd".parse::<DeviceFingerprint>().is_err());

        let invalid_hex = "z".repeat(64);

        assert!(invalid_hex.parse::<DeviceFingerprint>().is_err());

        let invalid_unicode = "é".repeat(32);

        assert!(invalid_unicode.parse::<DeviceFingerprint>().is_err());
    }

    // TEST 5: Reject an unexpected peer identity.
    #[test]
    fn rejects_mismatched_device_identity() {
        let trusted = DeviceIdentity::generate().unwrap();

        let unexpected = DeviceIdentity::generate().unwrap();

        let result = trusted
            .fingerprint()
            .verify_public_key(unexpected.public_key());

        assert!(matches!(result, Err(SecurityError::PeerIdentityMismatch)));
    }

    // TEST 6: Reject malformed public keys.
    #[test]
    fn rejects_invalid_public_keys() {
        assert!(DeviceFingerprint::from_public_key(&[]).is_err());

        assert!(DeviceFingerprint::from_public_key(&[1_u8; 16]).is_err());

        assert!(DeviceFingerprint::from_public_key(&[0_u8; NOISE_KEY_BYTES]).is_err());
    }
}
