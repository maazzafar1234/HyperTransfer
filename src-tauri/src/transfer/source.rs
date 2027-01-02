//! Source file preparation and bounded-memory streaming.

use std::fs::{self, File};

use std::io::{self, Read};

use std::sync::atomic::{AtomicBool, Ordering};

use crate::files::SelectedSource;

use crate::protocol::MAX_FILES_PER_MANIFEST;

use crate::protocol::manifest::{FileEntry, TransferManifest};

use crate::security::integrity::{FileDigest, FileIntegrity};

use crate::security::paths::validate_destination_name;

use super::{TransferError, TransferResult, TRANSFER_CHUNK_BYTES};

// ============================================================
// PREPARED SOURCE FILE
// ============================================================

#[derive(Debug)]
pub(crate) struct PreparedSource {
    source: SelectedSource,

    entry: FileEntry,
}

// ============================================================
// PREPARED TRANSFER
// ============================================================

#[derive(Debug)]
pub(crate) struct PreparedTransfer {
    manifest: TransferManifest,

    files: Vec<PreparedSource>,
}

// ============================================================
// PREPARE TRANSFER FROM NATIVE FILE SELECTION
// ============================================================

impl PreparedTransfer {
    pub(crate) fn new(sources: Vec<SelectedSource>) -> TransferResult<Self> {
        // ====================================================
        // VALIDATE FILE SELECTION
        // ====================================================

        if sources.is_empty() {
            return Err(TransferError::InvalidSelection("No files selected"));
        }

        if sources.len() > MAX_FILES_PER_MANIFEST {
            return Err(TransferError::InvalidSelection(
                "Too many files in one transfer manifest",
            ));
        }

        let mut files = Vec::with_capacity(sources.len());

        let mut entries = Vec::with_capacity(sources.len());

        // ====================================================
        // PREPARE INDIVIDUAL FILES
        // ====================================================

        for source in sources {
            // Require a portable destination filename.
            validate_destination_name(&source.name)?;

            // Ensure the source is still the file
            // selected by the user.
            validate_source_path(&source)?;

            // Generate a unique protocol file identifier.
            let entry = FileEntry::new(source.name.clone(), source.size_bytes)?;

            entries.push(entry.clone());

            files.push(PreparedSource { source, entry });
        }

        // ====================================================
        // CREATE TRANSFER MANIFEST
        // ====================================================

        let manifest = TransferManifest::new(entries)?;

        // Validate serialized manifest size before
        // opening the network transfer.
        manifest.to_bytes()?;

        Ok(Self { manifest, files })
    }

    // ========================================================
    // MANIFEST ACCESS
    // ========================================================

    pub(crate) fn manifest(&self) -> &TransferManifest {
        &self.manifest
    }

    // ========================================================
    // PREPARED FILES
    // ========================================================

    pub(crate) fn files(&self) -> &[PreparedSource] {
        &self.files
    }
}

// ============================================================
// PREPARED SOURCE IMPLEMENTATION
// ============================================================

impl PreparedSource {
    pub(crate) fn entry(&self) -> &FileEntry {
        &self.entry
    }

    // ========================================================
    // OPEN SOURCE FOR STREAMING
    // ========================================================

    pub(crate) fn open(&self) -> TransferResult<SourceReader> {
        // Revalidate before opening the file.
        validate_source_path(&self.source)?;

        // Open read-only.
        let file = File::open(&self.source.path)?;

        // Validate the opened file handle as well as
        // the previously validated path.
        let metadata = file.metadata()?;

        if !self.source.matches_metadata(&metadata) {
            return Err(TransferError::FileChanged);
        }

        Ok(SourceReader {
            file,

            source: self.source.clone(),

            integrity: FileIntegrity::new(self.entry.size_bytes),
        })
    }
}

// ============================================================
// VERIFY LOCAL SOURCE PATH
// ============================================================

fn validate_source_path(source: &SelectedSource) -> TransferResult<()> {
    let metadata = fs::symlink_metadata(&source.path)?;

    // Reject a newly introduced symbolic link.
    if metadata.file_type().is_symlink() {
        return Err(TransferError::FileChanged);
    }

    if !source.matches_metadata(&metadata) {
        return Err(TransferError::FileChanged);
    }

    // Detect changes to the resolved source path.
    let canonical = fs::canonicalize(&source.path)?;

    if canonical != source.path {
        return Err(TransferError::FileChanged);
    }

    Ok(())
}

// ============================================================
// STREAMING SOURCE READER
// ============================================================

pub(crate) struct SourceReader {
    file: File,

    source: SelectedSource,

    integrity: FileIntegrity,
}

// ============================================================
// SOURCE STREAMING IMPLEMENTATION
// ============================================================

impl SourceReader {
    // ========================================================
    // CURRENT FILE OFFSET
    // ========================================================

    pub(crate) fn offset(&self) -> u64 {
        self.integrity.processed_bytes()
    }

    // ========================================================
    // REMAINING FILE BYTES
    // ========================================================

    pub(crate) fn remaining_bytes(&self) -> u64 {
        self.integrity.remaining_bytes()
    }

    // ========================================================
    // READ THE NEXT BOUNDED CHUNK
    // ========================================================

    pub(crate) fn read_chunk(
        &mut self,
        buffer: &mut [u8],
        cancellation: &AtomicBool,
    ) -> TransferResult<usize> {
        check_cancellation(cancellation)?;

        // Enforce the existing protocol chunk size.
        if buffer.is_empty() || buffer.len() > TRANSFER_CHUNK_BYTES {
            return Err(TransferError::InvalidState(
                "Invalid source chunk buffer size",
            ));
        }

        let remaining = self.integrity.remaining_bytes();

        // Expected end of the source file.
        if remaining == 0 {
            return Ok(0);
        }

        let requested = remaining.min(buffer.len() as u64) as usize;

        let offset = self.integrity.processed_bytes();

        let mut filled = 0;

        // ====================================================
        // BOUNDED FILE READ
        // ====================================================

        while filled < requested {
            check_cancellation(cancellation)?;

            match self.file.read(&mut buffer[filled..requested]) {
                Ok(0) => {
                    // EOF before the expected size means
                    // the original file may have been
                    // truncated or replaced.
                    return Err(TransferError::FileChanged);
                }

                Ok(received) => {
                    filled += received;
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
        // UPDATE BLAKE3 HASH
        // ====================================================

        // Hash the same bytes that will be transmitted.
        //
        // No separate full-file hashing pass is needed.
        self.integrity.update_at(offset, &buffer[..filled])?;

        Ok(filled)
    }

    // ========================================================
    // COMPLETE SOURCE STREAM
    // ========================================================

    pub(crate) fn finish(mut self, cancellation: &AtomicBool) -> TransferResult<FileDigest> {
        check_cancellation(cancellation)?;

        // Require the full expected file size.
        if !self.integrity.is_complete() {
            return Err(TransferError::InvalidState(
                "Source file has not been read completely",
            ));
        }

        // ====================================================
        // CHECK FOR UNEXPECTED ADDITIONAL BYTES
        // ====================================================

        let mut extra = [0_u8; 1];

        loop {
            check_cancellation(cancellation)?;

            match self.file.read(&mut extra) {
                Ok(0) => break,

                Ok(_) => {
                    // The file grew beyond the manifest size.
                    return Err(TransferError::FileChanged);
                }

                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }

                Err(error) => {
                    return Err(error.into());
                }
            }
        }

        // ====================================================
        // FINAL SOURCE VERIFICATION
        // ====================================================

        let metadata = self.file.metadata()?;

        if !self.source.matches_metadata(&metadata) {
            return Err(TransferError::FileChanged);
        }

        validate_source_path(&self.source)?;

        check_cancellation(cancellation)?;

        // Return the BLAKE3 digest for the
        // transmitted file contents.
        Ok(self.integrity.finish()?)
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

    use std::path::{Path, PathBuf};

    use uuid::Uuid;

    use crate::files::SelectionState;

    // ========================================================
    // TEMPORARY TEST DIRECTORY
    // ========================================================

    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("hypertransfer-source-{}", Uuid::new_v4(),));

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
    // PREPARE SELECTED TEST FILES
    // ========================================================

    fn prepare(paths: Vec<PathBuf>) -> PreparedTransfer {
        let selection = SelectionState::default();

        selection.replace(paths).unwrap();

        PreparedTransfer::new(selection.selected_sources().unwrap()).unwrap()
    }

    // ========================================================
    // TEST 1: MANIFEST GENERATION
    // ========================================================

    #[test]
    fn prepares_manifest_from_selected_files() {
        let directory = TestDirectory::new();

        let first = directory.path().join("first.bin");

        let second = directory.path().join("second.bin");

        fs::write(&first, b"hello").unwrap();

        fs::write(&second, b"world").unwrap();

        let prepared = prepare(vec![first, second]);

        assert_eq!(prepared.manifest().total_bytes, 10);

        assert_eq!(prepared.manifest().file_count(), 2);

        assert_eq!(prepared.files()[0].entry().name, "first.bin");
    }

    // ========================================================
    // TEST 2: BOUNDED CHUNK STREAMING
    // ========================================================

    #[test]
    fn streams_multiple_chunks_and_calculates_digest() {
        let directory = TestDirectory::new();

        let path = directory.path().join("dataset.bin");

        let data = vec![42_u8; TRANSFER_CHUNK_BYTES + 17];

        fs::write(&path, &data).unwrap();

        let prepared = prepare(vec![path]);

        let mut reader = prepared.files()[0].open().unwrap();

        let cancellation = AtomicBool::new(false);

        let mut buffer = vec![0_u8; TRANSFER_CHUNK_BYTES];

        assert_eq!(reader.offset(), 0);

        let first = reader.read_chunk(&mut buffer, &cancellation).unwrap();

        assert_eq!(first, TRANSFER_CHUNK_BYTES);

        assert_eq!(reader.offset(), TRANSFER_CHUNK_BYTES as u64);

        let second = reader.read_chunk(&mut buffer, &cancellation).unwrap();

        assert_eq!(second, 17);

        assert_eq!(reader.remaining_bytes(), 0);

        assert_eq!(reader.read_chunk(&mut buffer, &cancellation,).unwrap(), 0);

        let digest = reader.finish(&cancellation).unwrap();

        assert_eq!(digest, *blake3::hash(&data).as_bytes());
    }

    // ========================================================
    // TEST 3: EMPTY FILE SUPPORT
    // ========================================================

    #[test]
    fn supports_zero_length_source_file() {
        let directory = TestDirectory::new();

        let path = directory.path().join("empty.bin");

        File::create(&path).unwrap();

        let prepared = prepare(vec![path]);

        let mut reader = prepared.files()[0].open().unwrap();

        let cancellation = AtomicBool::new(false);

        let mut buffer = vec![0_u8; TRANSFER_CHUNK_BYTES];

        assert_eq!(reader.read_chunk(&mut buffer, &cancellation,).unwrap(), 0);

        let digest = reader.finish(&cancellation).unwrap();

        assert_eq!(digest, *blake3::hash(b"").as_bytes());
    }

    // ========================================================
    // TEST 4: MODIFIED SOURCE FILE
    // ========================================================

    #[test]
    fn rejects_files_changed_after_selection() {
        let directory = TestDirectory::new();

        let path = directory.path().join("source.bin");

        fs::write(&path, b"original").unwrap();

        let selection = SelectionState::default();

        selection.replace(vec![path.clone()]).unwrap();

        fs::write(&path, b"modified source content").unwrap();

        let result = PreparedTransfer::new(selection.selected_sources().unwrap());

        assert!(matches!(result, Err(TransferError::FileChanged)));
    }

    // ========================================================
    // TEST 5: DUPLICATE DESTINATION NAMES
    // ========================================================

    #[test]
    fn rejects_duplicate_names_in_one_manifest() {
        let directory = TestDirectory::new();

        let first_dir = directory.path().join("first");

        let second_dir = directory.path().join("second");

        fs::create_dir(&first_dir).unwrap();

        fs::create_dir(&second_dir).unwrap();

        let first = first_dir.join("data.bin");

        let second = second_dir.join("data.bin");

        fs::write(&first, b"one").unwrap();

        fs::write(&second, b"two").unwrap();

        let selection = SelectionState::default();

        selection.replace(vec![first, second]).unwrap();

        let result = PreparedTransfer::new(selection.selected_sources().unwrap());

        assert!(result.is_err());
    }

    // ========================================================
    // TEST 6: INVALID CHUNK BUFFER
    // ========================================================

    #[test]
    fn rejects_oversized_source_chunk_buffer() {
        let directory = TestDirectory::new();

        let path = directory.path().join("data.bin");

        fs::write(&path, b"test").unwrap();

        let prepared = prepare(vec![path]);

        let mut reader = prepared.files()[0].open().unwrap();

        let cancellation = AtomicBool::new(false);

        let mut buffer = vec![0_u8; TRANSFER_CHUNK_BYTES + 1];

        assert!(reader.read_chunk(&mut buffer, &cancellation,).is_err());
    }

    // ========================================================
    // TEST 7: SOURCE CANCELLATION
    // ========================================================

    #[test]
    fn cancelled_source_read_is_rejected() {
        let directory = TestDirectory::new();

        let path = directory.path().join("data.bin");

        fs::write(&path, b"test").unwrap();

        let prepared = prepare(vec![path]);

        let mut reader = prepared.files()[0].open().unwrap();

        let cancellation = AtomicBool::new(true);

        let mut buffer = vec![0_u8; TRANSFER_CHUNK_BYTES];

        assert!(matches!(
            reader.read_chunk(&mut buffer, &cancellation,),
            Err(TransferError::Cancelled)
        ));
    }
}
