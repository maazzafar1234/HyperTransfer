//! Native file selection and trusted local source metadata.

use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

// ============================================================
// FRONTEND FILE METADATA
// ============================================================

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMetadata {
    pub name: String,

    pub display_path: String,

    pub size_bytes: String,
}

// ============================================================
// FRONTEND SELECTION METADATA
// ============================================================

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionMetadata {
    pub files: Vec<FileMetadata>,

    pub total_bytes: String,
}

// ============================================================
// INTERNAL TRUSTED FILE SOURCE
// ============================================================

// This structure remains inside Rust.
//
// The frontend cannot construct a SelectedSource
// or provide arbitrary paths through the transfer command.

#[derive(Clone, Debug)]
pub(crate) struct SelectedSource {
    pub(crate) path: PathBuf,

    pub(crate) name: String,

    pub(crate) size_bytes: u64,

    modified: Option<SystemTime>,

    #[cfg(unix)]
    device: u64,

    #[cfg(unix)]
    inode: u64,
}

// ============================================================
// SOURCE METADATA VALIDATION
// ============================================================

impl SelectedSource {
    fn from_metadata(path: PathBuf, name: String, metadata: &fs::Metadata) -> Self {
        Self {
            path,

            name,

            size_bytes: metadata.len(),

            modified: metadata.modified().ok(),

            #[cfg(unix)]
            device: metadata.dev(),

            #[cfg(unix)]
            inode: metadata.ino(),
        }
    }

    // Compare current metadata with the metadata captured
    // when the user selected the source file.
    pub(crate) fn matches_metadata(&self, metadata: &fs::Metadata) -> bool {
        if !metadata.is_file() {
            return false;
        }

        if metadata.len() != self.size_bytes {
            return false;
        }

        if metadata.modified().ok() != self.modified {
            return false;
        }

        // Unix systems can additionally compare
        // filesystem device and inode identifiers.
        #[cfg(unix)]
        {
            if metadata.dev() != self.device || metadata.ino() != self.inode {
                return false;
            }
        }

        true
    }
}

// ============================================================
// INTERNAL FILE SELECTION
// ============================================================

struct Selection {
    sources: Vec<SelectedSource>,

    metadata: SelectionMetadata,
}

// ============================================================
// THREAD-SAFE APPLICATION STATE
// ============================================================

#[derive(Default)]
pub struct SelectionState {
    current: Mutex<Option<Selection>>,

    last_drop: Mutex<Option<(Vec<PathBuf>, Instant)>>,
}

// ============================================================
// SAFE BYTE ACCOUNTING
// ============================================================

fn checked_total(sizes: impl IntoIterator<Item = u64>) -> Result<u64, String> {
    sizes.into_iter().try_fold(0u64, |sum, size| {
        sum.checked_add(size)
            .ok_or_else(|| "Combined file size exceeds supported byte accounting.".to_string())
    })
}

// ============================================================
// INSPECT SELECTED FILES
// ============================================================

fn inspect(paths: Vec<PathBuf>) -> Result<Selection, String> {
    let mut seen = HashSet::new();

    let mut sources = Vec::new();

    let mut files = Vec::new();

    let mut sizes = Vec::new();

    for path in paths {
        // ====================================================
        // VALIDATE FILE NAME
        // ====================================================

        let name = path
            .file_name()
            .ok_or_else(|| "Select a regular file, not a directory.".to_string())?
            .to_str()
            .ok_or_else(|| "The file name must contain valid UTF-8 characters.".to_string())?
            .to_string();

        // ====================================================
        // INSPECT ORIGINAL FILE
        // ====================================================

        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("Cannot inspect {name}: {error}"))?;

        // Reject direct symbolic-link selections.
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "{name} is a symbolic link. \
                 Select the original file instead."
            ));
        }

        // Reject directories, special files and devices.
        if !metadata.is_file() {
            return Err(format!(
                "{name} is not a regular file. \
                 Choose individual files."
            ));
        }

        // ====================================================
        // RESOLVE THE SOURCE PATH
        // ====================================================

        let canonical_path =
            fs::canonicalize(&path).map_err(|error| format!("Cannot resolve {name}: {error}"))?;

        // Prevent selecting the same resolved path twice.
        if !seen.insert(canonical_path.clone()) {
            continue;
        }

        // ====================================================
        // CAPTURE TRUSTED SOURCE INFORMATION
        // ====================================================

        let source = SelectedSource::from_metadata(canonical_path, name.clone(), &metadata);

        let resolved_metadata = fs::metadata(&source.path)
            .map_err(|error| format!("Cannot inspect resolved file {name}: {error}"))?;

        // Detect changes that occurred during selection.
        if !source.matches_metadata(&resolved_metadata) {
            return Err(format!(
                "{name} changed during file selection. \
                 Select the file again."
            ));
        }

        // ====================================================
        // CREATE FRONTEND METADATA
        // ====================================================

        sizes.push(source.size_bytes);

        files.push(FileMetadata {
            name,

            display_path: path.to_string_lossy().into_owned(),

            size_bytes: source.size_bytes.to_string(),
        });

        sources.push(source);
    }

    if files.is_empty() {
        return Err("No files selected.".to_string());
    }

    let total_bytes = checked_total(sizes)?.to_string();

    Ok(Selection {
        sources,

        metadata: SelectionMetadata { files, total_bytes },
    })
}

// ============================================================
// SELECTION STATE IMPLEMENTATION
// ============================================================

impl SelectionState {
    // ========================================================
    // FILTER DUPLICATE NATIVE DRAG-AND-DROP EVENTS
    // ========================================================

    pub fn accept_drop(&self, paths: &[PathBuf]) -> bool {
        let Ok(mut last) = self.last_drop.lock() else {
            return false;
        };

        let now = Instant::now();

        if let Some((previous, time)) = last.as_ref() {
            if previous.as_slice() == paths
                && now.duration_since(*time) < Duration::from_millis(300)
            {
                return false;
            }
        }

        *last = Some((paths.to_vec(), now));

        true
    }

    // ========================================================
    // REPLACE CURRENT SELECTION
    // ========================================================

    pub fn replace(&self, paths: Vec<PathBuf>) -> Result<SelectionMetadata, String> {
        let selection = inspect(paths)?;

        let metadata = selection.metadata.clone();

        // Only replace the existing selection after
        // validating the complete new selection.
        *self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())? = Some(selection);

        Ok(metadata)
    }

    // ========================================================
    // CLEAR CURRENT SELECTION
    // ========================================================

    pub fn clear(&self) -> Result<(), String> {
        *self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())? = None;

        Ok(())
    }

    // ========================================================
    // FRONTEND METADATA SNAPSHOT
    // ========================================================

    pub fn snapshot(&self) -> Result<Option<SelectionMetadata>, String> {
        let current = self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())?;

        Ok(current.as_ref().map(|selection| selection.metadata.clone()))
    }

    // ========================================================
    // RUST-ONLY TRANSFER SOURCE SNAPSHOT
    // ========================================================

    pub(crate) fn selected_sources(&self) -> Result<Vec<SelectedSource>, String> {
        let current = self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())?;

        let selection = current
            .as_ref()
            .ok_or_else(|| "Select files before starting a transfer.".to_string())?;

        // Return an independent source snapshot so the
        // transfer worker does not hold the selection lock.
        Ok(selection.sources.clone())
    }
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    use std::io::Write;
    use std::time::UNIX_EPOCH;

    // ========================================================
    // TEMPORARY DIRECTORY
    // ========================================================

    fn temp_dir() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        let dir = std::env::temp_dir().join(format!(
            "hypertransfer-test-{}-{unique}",
            std::process::id()
        ));

        fs::create_dir(&dir).unwrap();

        dir
    }

    // ========================================================
    // TEST 1: DUPLICATE NATIVE EVENTS
    // ========================================================

    #[test]
    fn duplicate_native_events_are_filtered() {
        let state = SelectionState::default();

        let a = vec![PathBuf::from("a")];

        let b = vec![PathBuf::from("b")];

        assert!(state.accept_drop(&a));

        assert!(!state.accept_drop(&a));

        assert!(state.accept_drop(&b));
    }

    // ========================================================
    // TEST 2: EXACT BYTE ACCOUNTING
    // ========================================================

    #[test]
    fn exact_byte_accounting_and_overflow() {
        assert_eq!(
            checked_total([1_000_000_000_000, 7,]).unwrap(),
            1_000_000_000_007
        );

        assert_eq!(
            checked_total([9_007_199_254_740_993, 1,]).unwrap(),
            9_007_199_254_740_994
        );

        assert!(checked_total([u64::MAX, 1]).is_err());
    }

    // ========================================================
    // TEST 3: INSPECT FILE METADATA
    // ========================================================

    #[test]
    fn inspect_files_without_reading_contents_and_ignore_duplicate_paths() {
        let dir = temp_dir();

        let a = dir.join("a.txt");

        let b = dir.join("empty.bin");

        fs::File::create(&a).unwrap().write_all(b"hello").unwrap();

        fs::File::create(&b).unwrap();

        let state = SelectionState::default();

        let selected = state.replace(vec![a.clone(), b.clone(), a]).unwrap();

        assert_eq!(selected.total_bytes, "5");

        assert_eq!(selected.files.len(), 2);

        assert_eq!(selected.files[0].name, "a.txt");

        assert_eq!(selected.files[1].size_bytes, "0");

        // Invalid selections preserve the previous selection.
        assert!(state.replace(vec![dir.clone()]).is_err());

        assert_eq!(state.snapshot().unwrap().unwrap().total_bytes, "5");

        state.clear().unwrap();

        assert!(state.snapshot().unwrap().is_none());

        fs::remove_dir_all(dir).unwrap();
    }

    // ========================================================
    // TEST 4: INTERNAL SOURCE SNAPSHOT
    // ========================================================

    #[test]
    fn source_snapshot_retains_selected_file_information() {
        let dir = temp_dir();

        let path = dir.join("dataset.bin");

        fs::write(&path, b"HyperTransfer").unwrap();

        let state = SelectionState::default();

        state.replace(vec![path.clone()]).unwrap();

        let sources = state.selected_sources().unwrap();

        assert_eq!(sources.len(), 1);

        assert_eq!(sources[0].path, fs::canonicalize(&path).unwrap());

        assert_eq!(sources[0].name, "dataset.bin");

        assert_eq!(sources[0].size_bytes, 13);

        state.clear().unwrap();

        // The transfer owns an independent snapshot.
        assert_eq!(sources[0].size_bytes, 13);

        fs::remove_dir_all(dir).unwrap();
    }

    // ========================================================
    // TEST 5: SOURCE FILE CHANGE DETECTION
    // ========================================================

    #[test]
    fn changed_source_metadata_is_detected() {
        let dir = temp_dir();

        let path = dir.join("source.bin");

        fs::write(&path, b"original").unwrap();

        let state = SelectionState::default();

        state.replace(vec![path.clone()]).unwrap();

        let sources = state.selected_sources().unwrap();

        assert!(sources[0].matches_metadata(&fs::metadata(&path).unwrap(),));

        // Change the source file after selection.
        fs::write(&path, b"changed file contents").unwrap();

        assert!(!sources[0].matches_metadata(&fs::metadata(&path).unwrap(),));

        fs::remove_dir_all(dir).unwrap();
    }

    // ========================================================
    // TEST 6: EMPTY SOURCE SELECTION
    // ========================================================

    #[test]
    fn source_snapshot_requires_file_selection() {
        let state = SelectionState::default();

        assert!(state.selected_sources().is_err());
    }

    // ========================================================
    // TEST 7: REJECT SYMBOLIC LINKS
    // ========================================================

    #[cfg(unix)]
    #[test]
    fn symbolic_link_sources_are_rejected() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir();

        let original = dir.join("original.txt");

        let link = dir.join("link.txt");

        fs::write(&original, b"Original file").unwrap();

        symlink(&original, &link).unwrap();

        let state = SelectionState::default();

        assert!(state.replace(vec![link]).is_err());

        fs::remove_dir_all(dir).unwrap();
    }
}
