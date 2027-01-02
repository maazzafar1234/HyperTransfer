//! Safe receiving-side file storage and integrity verification.

use std::fs::{self, File};

use std::io::{self, Write};

use std::path::{Path, PathBuf};

use std::sync::atomic::{AtomicBool, Ordering};

use crate::protocol::manifest::{FileEntry, TransferManifest};

use crate::security::paths::DestinationDirectory;

use crate::security::integrity::{FileDigest, FileIntegrity};

use super::{TransferError, TransferResult, TRANSFER_CHUNK_BYTES};

// ============================================================
// PREPARED DESTINATION
// ============================================================

pub(crate) struct PreparedDestination {
    directory: DestinationDirectory,

    manifest: TransferManifest,
}

// ============================================================
// PREPARE RECEIVER DESTINATION
// ============================================================

impl PreparedDestination {
    pub(crate) fn new(
        directory: DestinationDirectory,
        manifest: &TransferManifest,
    ) -> TransferResult<Self> {
        // Validate all metadata received from the sender.
        manifest.validate()?;

        validate_destination_root(directory.root())?;

        // ====================================================
        // VALIDATE EVERY DESTINATION FILE
        // ====================================================

        for entry in &manifest.files {
            // DestinationDirectory validates filenames
            // and prevents directory traversal.
            let path = directory.destination_path(&entry.name)?;

            ensure_destination_available(&path)?;
        }

        Ok(Self {
            directory,

            manifest: manifest.clone(),
        })
    }

    // ========================================================
    // CREATE STAGING FILE
    // ========================================================

    pub(crate) fn begin_file(&self, entry: &FileEntry) -> TransferResult<DestinationWriter> {
        entry.validate()?;

        validate_destination_root(self.directory.root())?;

        // Ensure the file belongs to the accepted manifest.
        let expected = self
            .manifest
            .files
            .iter()
            .find(|file| file.file_id == entry.file_id)
            .ok_or(TransferError::InvalidDestination(
                "File is not present in the transfer manifest",
            ))?;

        if expected != entry {
            return Err(TransferError::InvalidDestination(
                "Incoming file metadata does not match the manifest",
            ));
        }

        // Generate the final destination path.
        let final_path = self.directory.destination_path(&entry.name)?;

        ensure_destination_available(&final_path)?;

        // Create a new temporary staging file.
        //
        // Its filename is based on transfer and file UUIDs,
        // not a remote-supplied filesystem path.
        let staged = self
            .directory
            .create_staging_file(self.manifest.transfer_id, entry.file_id)?;

        let (staging_path, file) = staged.into_parts();

        Ok(DestinationWriter {
            root: self.directory.root().to_path_buf(),

            final_path,

            staging_path: Some(staging_path),

            file: Some(file),

            integrity: Some(FileIntegrity::new(entry.size_bytes)),
        })
    }
}

// ============================================================
// DESTINATION ROOT VALIDATION
// ============================================================

fn validate_destination_root(root: &Path) -> TransferResult<()> {
    let metadata = fs::symlink_metadata(root)?;

    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(TransferError::InvalidDestination(
            "Destination directory is no longer valid",
        ));
    }

    let canonical = fs::canonicalize(root)?;

    if canonical.as_path() != root {
        return Err(TransferError::InvalidDestination(
            "Destination directory has changed",
        ));
    }

    Ok(())
}

// ============================================================
// PREVENT EXISTING FILE OVERWRITES
// ============================================================

fn ensure_destination_available(path: &Path) -> TransferResult<()> {
    match fs::symlink_metadata(path) {
        // Reject existing files, directories and symlinks,
        // including dangling symbolic links.
        Ok(_) => Err(TransferError::DestinationExists),

        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),

        Err(error) => Err(error.into()),
    }
}

// ============================================================
// DESTINATION STREAMING WRITER
// ============================================================

pub(crate) struct DestinationWriter {
    root: PathBuf,

    final_path: PathBuf,

    staging_path: Option<PathBuf>,

    file: Option<File>,

    integrity: Option<FileIntegrity>,
}

// ============================================================
// DESTINATION WRITER IMPLEMENTATION
// ============================================================

impl DestinationWriter {
    // ========================================================
    // CURRENT RECEIVED OFFSET
    // ========================================================

    pub(crate) fn offset(&self) -> u64 {
        self.integrity
            .as_ref()
            .map(|integrity| integrity.processed_bytes())
            .unwrap_or(0)
    }

    // ========================================================
    // REMAINING EXPECTED FILE BYTES
    // ========================================================

    pub(crate) fn remaining_bytes(&self) -> u64 {
        self.integrity
            .as_ref()
            .map(|integrity| integrity.remaining_bytes())
            .unwrap_or(0)
    }

    // ========================================================
    // WRITE INCOMING FILE CHUNK
    // ========================================================

    pub(crate) fn write_chunk(
        &mut self,
        offset: u64,
        data: &[u8],
        cancellation: &AtomicBool,
    ) -> TransferResult<()> {
        check_cancellation(cancellation)?;

        // ====================================================
        // VALIDATE CHUNK SIZE
        // ====================================================

        if data.is_empty() || data.len() > TRANSFER_CHUNK_BYTES {
            return Err(TransferError::InvalidRecord(
                "Invalid incoming file chunk size",
            ));
        }

        let integrity = self.integrity.as_mut().ok_or(TransferError::InvalidState(
            "Destination integrity state unavailable",
        ))?;

        // ====================================================
        // VALIDATE CHUNK OFFSET
        // ====================================================

        if offset != integrity.processed_bytes() {
            return Err(TransferError::InvalidRecord("Unexpected file chunk offset"));
        }

        // Reject chunks extending beyond the expected size.
        if data.len() as u64 > integrity.remaining_bytes() {
            return Err(TransferError::InvalidRecord(
                "File chunk exceeds expected file size",
            ));
        }

        let file = self
            .file
            .as_mut()
            .ok_or(TransferError::InvalidState("Destination file is not open"))?;

        // ====================================================
        // WRITE DATA TO TEMPORARY FILE
        // ====================================================

        let mut written = 0;

        while written < data.len() {
            check_cancellation(cancellation)?;

            match file.write(&data[written..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "Unable to write destination file",
                    )
                    .into());
                }

                Ok(count) => {
                    written += count;
                }

                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }

                Err(error) => {
                    return Err(error.into());
                }
            }
        }

        check_cancellation(cancellation)?;

        // ====================================================
        // UPDATE BLAKE3 INTEGRITY HASH
        // ====================================================

        integrity.update_at(offset, data)?;

        Ok(())
    }

    // ========================================================
    // VERIFY AND FINALIZE RECEIVED FILE
    // ========================================================

    pub(crate) fn finish(
        mut self,
        expected_digest: &FileDigest,
        cancellation: &AtomicBool,
    ) -> TransferResult<PathBuf> {
        check_cancellation(cancellation)?;

        // ====================================================
        // TAKE OWNERSHIP OF INTEGRITY STATE
        // ====================================================

        let integrity = self.integrity.take().ok_or(TransferError::InvalidState(
            "Destination integrity state unavailable",
        ))?;

        if !integrity.is_complete() {
            return Err(TransferError::InvalidState("Received file is incomplete"));
        }

        let expected_size = integrity.expected_bytes();

        // Verify the sender's BLAKE3 digest against
        // the received plaintext bytes.
        integrity.verify(expected_digest)?;

        // ====================================================
        // VERIFY STAGED FILE SIZE
        // ====================================================

        let file = self
            .file
            .take()
            .ok_or(TransferError::InvalidState("Destination file is not open"))?;

        if file.metadata()?.len() != expected_size {
            return Err(TransferError::InvalidState(
                "Staged file size does not match the manifest",
            ));
        }

        check_cancellation(cancellation)?;

        // Synchronize file contents with the filesystem
        // before publishing the final filename.
        file.sync_all()?;

        // Close the staging file handle.
        drop(file);

        // ====================================================
        // FINAL DESTINATION VALIDATION
        // ====================================================

        validate_destination_root(&self.root)?;

        ensure_destination_available(&self.final_path)?;

        check_cancellation(cancellation)?;

        let staging = self
            .staging_path
            .as_ref()
            .ok_or(TransferError::InvalidState("Staging file path unavailable"))?
            .clone();

        // ====================================================
        // PUBLISH VERIFIED FILE WITHOUT OVERWRITING
        // ====================================================

        // A hard link creates the final filename without
        // copying the file contents or replacing an
        // existing destination.
        //
        // If the filesystem does not support hard links,
        // fail safely rather than using an unsafe overwrite.

        match fs::hard_link(&staging, &self.final_path) {
            Ok(()) => {}

            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(TransferError::DestinationExists);
            }

            Err(error) => {
                // Some platforms report a different error
                // kind when the destination already exists.
                if fs::symlink_metadata(&self.final_path).is_ok() {
                    return Err(TransferError::DestinationExists);
                }

                return Err(error.into());
            }
        }

        // ====================================================
        // REMOVE TEMPORARY STAGING NAME
        // ====================================================

        // The final file now points to the verified file data.
        // Removing the temporary name does not delete it.

        if fs::remove_file(&staging).is_ok() {
            self.staging_path = None;
        }

        // Drop will retry staging cleanup if necessary.
        Ok(self.final_path.clone())
    }
}

// ============================================================
// AUTOMATIC STAGING CLEANUP
// ============================================================

impl Drop for DestinationWriter {
    fn drop(&mut self) {
        // Close the file before attempting cleanup.
        drop(self.file.take());

        // Remove incomplete or cancelled staging files.
        if let Some(path) = self.staging_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

// ============================================================
// CANCELLATION CHECK
// ============================================================

fn check_cancellation(cancellation: &AtomicBool) -> TransferResult<()> {
    if cancellation.load(Ordering::Acquire) {
        return Err(TransferError::Cancelled);
    }

    Ok(())
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    use uuid::Uuid;

    // ========================================================
    // TEMPORARY DIRECTORY
    // ========================================================

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("hypertransfer-destination-{}", Uuid::new_v4(),));

            fs::create_dir(&path).unwrap();

            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    // ========================================================
    // TEST DESTINATION PREPARATION
    // ========================================================

    fn prepare(directory: &Path, name: &str, size: u64) -> (PreparedDestination, FileEntry) {
        let entry = FileEntry::new(name, size).unwrap();

        let manifest = TransferManifest::new(vec![entry.clone()]).unwrap();

        let destination = DestinationDirectory::new(directory).unwrap();

        let prepared = PreparedDestination::new(destination, &manifest).unwrap();

        (prepared, entry)
    }

    fn staging_count(directory: &Path) -> usize {
        fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".hypertransfer-")
            })
            .count()
    }

    // ========================================================
    // TEST 1: VERIFIED FILE FINALIZATION
    // ========================================================

    #[test]
    fn received_file_is_verified_and_finalized() {
        let directory = TestDirectory::new();

        let data = b"HyperTransfer";

        let (prepared, entry) = prepare(directory.path(), "received.bin", data.len() as u64);

        let cancellation = AtomicBool::new(false);

        let mut writer = prepared.begin_file(&entry).unwrap();

        writer.write_chunk(0, &data[..5], &cancellation).unwrap();

        writer.write_chunk(5, &data[5..], &cancellation).unwrap();

        assert_eq!(writer.remaining_bytes(), 0);

        assert_eq!(writer.offset(), data.len() as u64);

        let digest = *blake3::hash(data).as_bytes();

        let path = writer.finish(&digest, &cancellation).unwrap();

        assert_eq!(fs::read(path).unwrap(), data.to_vec());

        assert_eq!(staging_count(directory.path()), 0);
    }

    // ========================================================
    // TEST 2: INCORRECT CHUNK OFFSET
    // ========================================================

    #[test]
    fn rejects_incorrect_chunk_offset() {
        let directory = TestDirectory::new();

        let (prepared, entry) = prepare(directory.path(), "received.bin", 5);

        let cancellation = AtomicBool::new(false);

        let mut writer = prepared.begin_file(&entry).unwrap();

        assert!(matches!(
            writer.write_chunk(10, b"hello", &cancellation,),
            Err(TransferError::InvalidRecord(_))
        ));
    }

    // ========================================================
    // TEST 3: INCORRECT FILE DIGEST
    // ========================================================

    #[test]
    fn corrupt_file_is_not_published() {
        let directory = TestDirectory::new();

        let (prepared, entry) = prepare(directory.path(), "received.bin", 5);

        let cancellation = AtomicBool::new(false);

        let mut writer = prepared.begin_file(&entry).unwrap();

        writer.write_chunk(0, b"hello", &cancellation).unwrap();

        let wrong_digest = *blake3::hash(b"wrong").as_bytes();

        assert!(writer.finish(&wrong_digest, &cancellation,).is_err());

        assert!(!directory.path().join("received.bin").exists());

        assert_eq!(staging_count(directory.path()), 0);
    }

    // ========================================================
    // TEST 4: PREVENT EXISTING FILE OVERWRITE
    // ========================================================

    #[test]
    fn existing_destination_is_rejected() {
        let directory = TestDirectory::new();

        let path = directory.path().join("existing.bin");

        fs::write(&path, b"original contents").unwrap();

        let entry = FileEntry::new("existing.bin", 5).unwrap();

        let manifest = TransferManifest::new(vec![entry]).unwrap();

        let destination = DestinationDirectory::new(directory.path()).unwrap();

        let result = PreparedDestination::new(destination, &manifest);

        assert!(matches!(result, Err(TransferError::DestinationExists)));

        assert_eq!(fs::read(path).unwrap(), b"original contents".to_vec());
    }

    // ========================================================
    // TEST 5: FINAL DESTINATION CONFLICT
    // ========================================================

    #[test]
    fn finalization_does_not_replace_a_new_existing_file() {
        let directory = TestDirectory::new();

        let (prepared, entry) = prepare(directory.path(), "received.bin", 5);

        let cancellation = AtomicBool::new(false);

        let mut writer = prepared.begin_file(&entry).unwrap();

        writer.write_chunk(0, b"hello", &cancellation).unwrap();

        let final_path = directory.path().join("received.bin");

        fs::write(&final_path, b"another file").unwrap();

        let digest = *blake3::hash(b"hello").as_bytes();

        assert!(matches!(
            writer.finish(&digest, &cancellation,),
            Err(TransferError::DestinationExists)
        ));

        assert_eq!(fs::read(final_path).unwrap(), b"another file".to_vec());
    }

    // ========================================================
    // TEST 6: CANCELLED TRANSFER CLEANUP
    // ========================================================

    #[test]
    fn cancellation_removes_incomplete_staging_file() {
        let directory = TestDirectory::new();

        let (prepared, entry) = prepare(directory.path(), "received.bin", 10);

        let mut writer = prepared.begin_file(&entry).unwrap();

        let cancellation = AtomicBool::new(false);

        writer.write_chunk(0, b"hello", &cancellation).unwrap();

        cancellation.store(true, Ordering::Release);

        assert!(matches!(
            writer.write_chunk(5, b"world", &cancellation,),
            Err(TransferError::Cancelled)
        ));

        drop(writer);

        assert_eq!(staging_count(directory.path()), 0);

        assert!(!directory.path().join("received.bin").exists());
    }

    // ========================================================
    // TEST 7: EMPTY FILE FINALIZATION
    // ========================================================

    #[test]
    fn supports_empty_destination_file() {
        let directory = TestDirectory::new();

        let (prepared, entry) = prepare(directory.path(), "empty.bin", 0);

        let cancellation = AtomicBool::new(false);

        let writer = prepared.begin_file(&entry).unwrap();

        let digest = *blake3::hash(b"").as_bytes();

        let path = writer.finish(&digest, &cancellation).unwrap();

        assert_eq!(fs::metadata(path).unwrap().len(), 0);
    }

    // ========================================================
    // TEST 8: INCOMPLETE FILE
    // ========================================================

    #[test]
    fn incomplete_file_cannot_be_finalized() {
        let directory = TestDirectory::new();

        let (prepared, entry) = prepare(directory.path(), "received.bin", 10);

        let cancellation = AtomicBool::new(false);

        let mut writer = prepared.begin_file(&entry).unwrap();

        writer.write_chunk(0, b"hello", &cancellation).unwrap();

        let digest = *blake3::hash(b"hello").as_bytes();

        assert!(writer.finish(&digest, &cancellation,).is_err());

        assert_eq!(staging_count(directory.path()), 0);
    }
}
