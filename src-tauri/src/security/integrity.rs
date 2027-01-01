//! Streaming file integrity verification using BLAKE3.

use std::io::{self, Read};

use super::{SecurityError, SecurityResult, DIGEST_BYTES};

use crate::protocol::ProtocolError;

// ==========================================
// FILE HASH CONFIGURATION
// ==========================================

// Fixed-size buffer for streaming file hashing.
pub const HASH_BUFFER_BYTES: usize = 64 * 1024;

// 256-bit BLAKE3 digest.
pub type FileDigest = [u8; DIGEST_BYTES];

// ==========================================
// FILE INTEGRITY STATE
// ==========================================

pub struct FileIntegrity {
    hasher: blake3::Hasher,

    expected_bytes: u64,

    processed_bytes: u64,
}

// ==========================================
// FILE INTEGRITY IMPLEMENTATION
// ==========================================

impl FileIntegrity {
    // Initialize integrity verification.
    pub fn new(expected_bytes: u64) -> Self {
        Self {
            hasher: blake3::Hasher::new(),

            expected_bytes,

            processed_bytes: 0,
        }
    }

    // ==========================================
    // UPDATE FILE HASH
    // ==========================================

    pub fn update(&mut self, data: &[u8]) -> SecurityResult<()> {
        let data_length =
            u64::try_from(data.len()).map_err(|_| SecurityError::ByteCountOverflow)?;

        // Prevent byte count overflow.
        let new_total = self
            .processed_bytes
            .checked_add(data_length)
            .ok_or(SecurityError::ByteCountOverflow)?;

        // Reject data beyond the declared file size.
        if new_total > self.expected_bytes {
            return Err(SecurityError::SizeMismatch {
                expected: self.expected_bytes,

                actual: new_total,
            });
        }

        // Incrementally update the hash.
        self.hasher.update(data);

        self.processed_bytes = new_total;

        Ok(())
    }

    // ==========================================
    // UPDATE HASH AT A SPECIFIC FILE OFFSET
    // ==========================================

    pub fn update_at(&mut self, offset: u64, data: &[u8]) -> SecurityResult<()> {
        // File data must arrive in sequence.
        if offset != self.processed_bytes {
            return Err(ProtocolError::InvalidFrame("Unexpected file chunk offset").into());
        }

        self.update(data)
    }

    // ==========================================
    // BYTE COUNT INFORMATION
    // ==========================================

    pub fn processed_bytes(&self) -> u64 {
        self.processed_bytes
    }

    pub fn expected_bytes(&self) -> u64 {
        self.expected_bytes
    }

    pub fn remaining_bytes(&self) -> u64 {
        self.expected_bytes - self.processed_bytes
    }

    pub fn is_complete(&self) -> bool {
        self.processed_bytes == self.expected_bytes
    }

    // ==========================================
    // FINALIZE FILE HASH
    // ==========================================

    pub fn finish(self) -> SecurityResult<FileDigest> {
        // Verify exact file size.
        if self.processed_bytes != self.expected_bytes {
            return Err(SecurityError::SizeMismatch {
                expected: self.expected_bytes,

                actual: self.processed_bytes,
            });
        }

        let digest = self.hasher.finalize();

        Ok(*digest.as_bytes())
    }

    // ==========================================
    // VERIFY EXPECTED FILE HASH
    // ==========================================

    pub fn verify(self, expected_digest: &FileDigest) -> SecurityResult<()> {
        let actual_digest = self.finish()?;

        verify_digest(&actual_digest, expected_digest)
    }
}

// ==========================================
// DIGEST COMPARISON
// ==========================================

pub fn verify_digest(
    actual_digest: &FileDigest,

    expected_digest: &FileDigest,
) -> SecurityResult<()> {
    if actual_digest != expected_digest {
        return Err(SecurityError::IntegrityMismatch);
    }

    Ok(())
}

// ==========================================
// STREAMING READER HASHING
// ==========================================

// Hash data from the current position of an open
// reader without loading the complete file into RAM.

pub fn hash_reader<R: Read + ?Sized>(
    reader: &mut R,

    expected_bytes: u64,
) -> SecurityResult<FileDigest> {
    let mut integrity = FileIntegrity::new(expected_bytes);

    let mut buffer = vec![0_u8; HASH_BUFFER_BYTES];

    loop {
        let bytes_read = match reader.read(&mut buffer) {
            Ok(count) => count,

            // Retry interrupted read operations.
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        };

        // End of file.
        if bytes_read == 0 {
            break;
        }

        integrity.update(&buffer[..bytes_read])?;
    }

    integrity.finish()
}

// ==========================================
// VERIFY STREAMING READER
// ==========================================

pub fn verify_reader<R: Read + ?Sized>(
    reader: &mut R,

    expected_bytes: u64,

    expected_digest: &FileDigest,
) -> SecurityResult<()> {
    let actual_digest = hash_reader(reader, expected_bytes)?;

    verify_digest(&actual_digest, expected_digest)
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    use std::io::Cursor;

    // TEST 1: Incremental hashing accuracy.
    #[test]
    fn incremental_hash_matches_blake3() {
        let data = b"HyperTransfer";

        let mut integrity = FileIntegrity::new(data.len() as u64);

        integrity.update(b"Hyper").unwrap();

        assert_eq!(integrity.processed_bytes(), 5,);

        assert_eq!(integrity.remaining_bytes(), 8,);

        integrity.update(b"Transfer").unwrap();

        assert!(integrity.is_complete());

        let digest = integrity.finish().unwrap();

        let expected = blake3::hash(data);

        assert_eq!(digest, *expected.as_bytes(),);
    }

    // TEST 2: Support empty files.
    #[test]
    fn empty_file_integrity_is_valid() {
        let integrity = FileIntegrity::new(0);

        assert!(integrity.is_complete());

        let digest = integrity.finish().unwrap();

        let expected = blake3::hash(b"");

        assert_eq!(digest, *expected.as_bytes(),);
    }

    // TEST 3: Reject incomplete files.
    #[test]
    fn rejects_incomplete_file() {
        let mut integrity = FileIntegrity::new(100);

        integrity.update(&[1_u8; 50]).unwrap();

        assert!(!integrity.is_complete());

        assert!(matches!(
            integrity.finish(),
            Err(SecurityError::SizeMismatch {
                expected: 100,

                actual: 50,
            })
        ));
    }

    // TEST 4: Reject excessive file data.
    #[test]
    fn rejects_excess_file_bytes() {
        let mut integrity = FileIntegrity::new(10);

        integrity.update(&[1_u8; 5]).unwrap();

        let result = integrity.update(&[2_u8; 6]);

        assert!(matches!(
            result,
            Err(SecurityError::SizeMismatch {
                expected: 10,

                actual: 11,
            })
        ));

        // Invalid data must not change hash state.
        assert_eq!(integrity.processed_bytes(), 5,);
    }

    // TEST 5: Reject out-of-order chunks.
    #[test]
    fn rejects_unexpected_chunk_offsets() {
        let mut integrity = FileIntegrity::new(6);

        integrity.update_at(0, b"abc").unwrap();

        // Offset should now be 3, not 0.
        assert!(integrity.update_at(0, b"xyz",).is_err());

        assert_eq!(integrity.processed_bytes(), 3,);

        integrity.update_at(3, b"def").unwrap();

        let digest = integrity.finish().unwrap();

        assert_eq!(digest, *blake3::hash(b"abcdef").as_bytes(),);
    }

    // TEST 6: Detect corrupted file contents.
    #[test]
    fn detects_file_corruption() {
        let original = b"original file";

        let modified = b"modified file";

        let expected_digest = *blake3::hash(original).as_bytes();

        let mut integrity = FileIntegrity::new(original.len() as u64);

        integrity.update(modified).unwrap();

        assert!(matches!(
            integrity.verify(&expected_digest),
            Err(SecurityError::IntegrityMismatch)
        ));
    }

    // TEST 7: Streaming reader hashing.
    #[test]
    fn hashes_data_across_multiple_buffers() {
        let data = vec![42_u8; HASH_BUFFER_BYTES * 3 + 17];

        let mut reader = Cursor::new(&data);

        let digest = hash_reader(&mut reader, data.len() as u64).unwrap();

        let expected = blake3::hash(&data);

        assert_eq!(digest, *expected.as_bytes(),);
    }

    // TEST 8: Reader integrity and size validation.
    #[test]
    fn verifies_reader_size_and_digest() {
        let expected = *blake3::hash(b"abc").as_bytes();

        let mut valid_reader = Cursor::new(b"abc");

        assert!(verify_reader(&mut valid_reader, 3, &expected,).is_ok());

        let mut incomplete_reader = Cursor::new(b"ab");

        assert!(verify_reader(&mut incomplete_reader, 3, &expected,).is_err());

        let mut oversized_reader = Cursor::new(b"abcd");

        assert!(verify_reader(&mut oversized_reader, 3, &expected,).is_err());

        let mut corrupted_reader = Cursor::new(b"xyz");

        assert!(matches!(
            verify_reader(&mut corrupted_reader, 3, &expected,),
            Err(SecurityError::IntegrityMismatch)
        ));
    }

    // TEST 9: Prevent integer overflow.
    #[test]
    fn rejects_byte_count_overflow() {
        let mut integrity = FileIntegrity::new(u64::MAX);

        // Simulate reaching the maximum byte counter.
        // No large memory allocation is required.
        integrity.processed_bytes = u64::MAX;

        assert!(matches!(
            integrity.update(&[1]),
            Err(SecurityError::ByteCountOverflow)
        ));
    }
}
