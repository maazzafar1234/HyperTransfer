//! Transfer manifest creation and validation.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

use super::{
    validate_version, ProtocolError, MAX_FILES_PER_MANIFEST, MAX_FILE_NAME_BYTES,
    MAX_MANIFEST_BYTES, PROTOCOL_VERSION,
};

// ==========================================
// FILE METADATA
// ==========================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileEntry {
    pub file_id: Uuid,

    pub name: String,

    pub size_bytes: u64,
}

impl FileEntry {
    // Create file metadata with a unique identifier.
    pub fn new(name: impl Into<String>, size_bytes: u64) -> Result<Self, ProtocolError> {
        let entry = Self {
            file_id: Uuid::new_v4(),

            name: name.into(),

            size_bytes,
        };

        entry.validate()?;

        Ok(entry)
    }

    // Validate individual file metadata.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.file_id.is_nil() {
            return Err(ProtocolError::InvalidManifest(
                "File identifier cannot be empty",
            ));
        }

        validate_manifest_name(&self.name)?;

        Ok(())
    }
}

// ==========================================
// TRANSFER MANIFEST
// ==========================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferManifest {
    pub protocol_version: u16,

    pub transfer_id: Uuid,

    pub files: Vec<FileEntry>,

    pub total_bytes: u64,
}

// ==========================================
// MANIFEST IMPLEMENTATION
// ==========================================

impl TransferManifest {
    // Create a new transfer manifest.
    pub fn new(files: Vec<FileEntry>) -> Result<Self, ProtocolError> {
        validate_file_count(files.len())?;

        let total_bytes = calculate_total_bytes(&files)?;

        let manifest = Self {
            protocol_version: PROTOCOL_VERSION,

            transfer_id: Uuid::new_v4(),

            files,

            total_bytes,
        };

        manifest.validate()?;

        Ok(manifest)
    }

    // ==========================================
    // MANIFEST VALIDATION
    // ==========================================

    pub fn validate(&self) -> Result<(), ProtocolError> {
        // Validate protocol compatibility.
        validate_version(self.protocol_version)?;

        // Validate transfer identifier.
        if self.transfer_id.is_nil() {
            return Err(ProtocolError::InvalidManifest(
                "Transfer identifier cannot be empty",
            ));
        }

        // Validate number of files.
        validate_file_count(self.files.len())?;

        let mut file_ids = HashSet::with_capacity(self.files.len());

        let mut file_names = HashSet::with_capacity(self.files.len());

        // Validate every individual file.
        for file in &self.files {
            file.validate()?;

            // Reject duplicate file identifiers.
            if !file_ids.insert(file.file_id) {
                return Err(ProtocolError::InvalidManifest("Duplicate file identifier"));
            }

            // Reject obvious filename collisions.
            if !file_names.insert(file.name.to_lowercase()) {
                return Err(ProtocolError::InvalidManifest("Duplicate file name"));
            }
        }

        // Validate total file size.
        let calculated_total = calculate_total_bytes(&self.files)?;

        if calculated_total != self.total_bytes {
            return Err(ProtocolError::InvalidManifest(
                "Total file size does not match manifest",
            ));
        }

        Ok(())
    }

    // ==========================================
    // JSON SERIALIZATION
    // ==========================================

    pub fn to_bytes(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;

        let data = serde_json::to_vec(self)
            .map_err(|_| ProtocolError::InvalidManifest("Unable to serialize transfer manifest"))?;

        // Prevent oversized manifest messages.
        if data.len() > MAX_MANIFEST_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        Ok(data)
    }

    // ==========================================
    // JSON DESERIALIZATION
    // ==========================================

    pub fn from_bytes(data: &[u8]) -> Result<Self, ProtocolError> {
        if data.is_empty() {
            return Err(ProtocolError::InvalidManifest("Manifest cannot be empty"));
        }

        if data.len() > MAX_MANIFEST_BYTES {
            return Err(ProtocolError::FrameTooLarge);
        }

        let manifest: Self = serde_json::from_slice(data)
            .map_err(|_| ProtocolError::InvalidManifest("Invalid manifest JSON"))?;

        // Never trust metadata received from another peer
        // without validating it.
        manifest.validate()?;

        Ok(manifest)
    }

    // Return total number of files.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
}

// ==========================================
// FILE COUNT VALIDATION
// ==========================================

fn validate_file_count(count: usize) -> Result<(), ProtocolError> {
    if count == 0 {
        return Err(ProtocolError::InvalidManifest(
            "Manifest must contain at least one file",
        ));
    }

    if count > MAX_FILES_PER_MANIFEST {
        return Err(ProtocolError::InvalidManifest(
            "Too many files in transfer manifest",
        ));
    }

    Ok(())
}

// ==========================================
// SAFE BYTE CALCULATION
// ==========================================

fn calculate_total_bytes(files: &[FileEntry]) -> Result<u64, ProtocolError> {
    files.iter().try_fold(0_u64, |total, file| {
        total
            .checked_add(file.size_bytes)
            .ok_or(ProtocolError::InvalidManifest(
                "Combined file size exceeds u64 limit",
            ))
    })
}

// ==========================================
// MANIFEST FILENAME VALIDATION
// ==========================================

fn validate_manifest_name(name: &str) -> Result<(), ProtocolError> {
    // Reject empty filenames.
    if name.trim().is_empty() {
        return Err(ProtocolError::InvalidManifest("File name cannot be empty"));
    }

    // Enforce protocol filename length.
    if name.len() > MAX_FILE_NAME_BYTES {
        return Err(ProtocolError::InvalidManifest(
            "File name exceeds maximum length",
        ));
    }

    // Reject relative directory references.
    if name == "." || name == ".." {
        return Err(ProtocolError::InvalidManifest("Invalid relative file name"));
    }

    // Reject path separators, control characters and
    // characters invalid in portable filenames.
    if name.chars().any(|character| {
        character.is_control()
            || matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
    }) {
        return Err(ProtocolError::InvalidManifest(
            "File name contains prohibited characters",
        ));
    }

    // Reject ambiguous trailing characters.
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(ProtocolError::InvalidManifest(
            "File name has invalid trailing characters",
        ));
    }

    Ok(())
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    // TEST 1: Large file sizes and serialization.
    #[test]
    fn large_file_manifest_round_trip() {
        let files = vec![
            FileEntry::new("backup.zip", 1_000_000_000_000).unwrap(),
            FileEntry::new("dataset.bin", 500_000_000_000).unwrap(),
            FileEntry::new("empty.txt", 0).unwrap(),
        ];

        let manifest = TransferManifest::new(files).unwrap();

        assert_eq!(manifest.total_bytes, 1_500_000_000_000);

        assert_eq!(manifest.file_count(), 3);

        let encoded = manifest.to_bytes().unwrap();

        let decoded = TransferManifest::from_bytes(&encoded).unwrap();

        assert_eq!(manifest, decoded);
    }

    // TEST 2: Empty and oversized manifests.
    #[test]
    fn rejects_invalid_file_counts() {
        assert!(TransferManifest::new(vec![]).is_err());

        let entry = FileEntry::new("sample.bin", 10).unwrap();

        let files = vec![entry; MAX_FILES_PER_MANIFEST + 1];

        assert!(TransferManifest::new(files).is_err());
    }

    // TEST 3: Duplicate IDs and names.
    #[test]
    fn rejects_duplicate_files() {
        let entry = FileEntry::new("sample.bin", 100).unwrap();

        let duplicate_entries = vec![entry.clone(), entry];

        assert!(TransferManifest::new(duplicate_entries).is_err());

        let duplicate_names = vec![
            FileEntry::new("Report.pdf", 100).unwrap(),
            FileEntry::new("report.pdf", 200).unwrap(),
        ];

        assert!(TransferManifest::new(duplicate_names).is_err());
    }

    // TEST 4: Incorrect byte totals and overflow.
    #[test]
    fn rejects_invalid_byte_totals() {
        let files = vec![
            FileEntry::new("huge.bin", u64::MAX).unwrap(),
            FileEntry::new("extra.bin", 1).unwrap(),
        ];

        assert!(TransferManifest::new(files).is_err());

        let mut manifest =
            TransferManifest::new(vec![FileEntry::new("sample.bin", 100).unwrap()]).unwrap();

        manifest.total_bytes = 50;

        assert!(manifest.validate().is_err());

        assert!(manifest.to_bytes().is_err());
    }

    // TEST 5: Unsafe or invalid filenames.
    #[test]
    fn rejects_invalid_file_names() {
        let invalid_names = [
            "",
            ".",
            "..",
            "../secret.txt",
            "/etc/passwd",
            "C:\\secret.txt",
            "folder/file.txt",
            "file?.txt",
            "file.txt ",
            "file.txt\0",
        ];

        for name in invalid_names {
            assert!(
                FileEntry::new(name, 100).is_err(),
                "Unexpected valid filename: {:?}",
                name,
            );
        }
    }

    // TEST 6: Protocol and manifest size limits.
    #[test]
    fn rejects_invalid_version_and_size() {
        let mut manifest =
            TransferManifest::new(vec![FileEntry::new("file.bin", 100).unwrap()]).unwrap();

        manifest.protocol_version = 999;

        assert_eq!(
            manifest.validate(),
            Err(ProtocolError::UnsupportedVersion(999))
        );

        let oversized_data = vec![0_u8; MAX_MANIFEST_BYTES + 1];

        assert_eq!(
            TransferManifest::from_bytes(&oversized_data),
            Err(ProtocolError::FrameTooLarge)
        );
    }

    // TEST 7: Reject unexpected JSON properties.
    #[test]
    fn rejects_unknown_json_fields() {
        let manifest =
            TransferManifest::new(vec![FileEntry::new("test.bin", 10).unwrap()]).unwrap();

        let data = manifest.to_bytes().unwrap();

        let mut json: serde_json::Value = serde_json::from_slice(&data).unwrap();

        json["unexpectedField"] = serde_json::Value::Bool(true);

        let modified = serde_json::to_vec(&json).unwrap();

        assert!(TransferManifest::from_bytes(&modified).is_err());
    }
}
