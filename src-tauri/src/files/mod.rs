use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

// Metadata for an individual file
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMetadata {
    pub name: String,
    pub display_path: String,
    pub size_bytes: String,
}

// Metadata for all selected files
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionMetadata {
    pub files: Vec<FileMetadata>,
    pub total_bytes: String,
}

// Store original file paths and metadata
struct Selection {
    #[allow(dead_code)]
    paths: Vec<PathBuf>,
    metadata: SelectionMetadata,
}

// Thread-safe file selection state
#[derive(Default)]
pub struct SelectionState {
    current: Mutex<Option<Selection>>,
    last_drop: Mutex<Option<(Vec<PathBuf>, Instant)>>,
}

// Calculate total file size safely
fn checked_total(
    sizes: impl IntoIterator<Item = u64>,
) -> Result<u64, String> {
    sizes.into_iter().try_fold(0u64, |sum, size| {
        sum.checked_add(size).ok_or_else(|| {
            "Combined file size exceeds supported byte accounting."
                .to_string()
        })
    })
}

// Retrieve metadata without reading file contents
fn inspect(paths: Vec<PathBuf>) -> Result<Selection, String> {
    let mut seen = HashSet::new();
    let mut accepted = Vec::new();
    let mut files = Vec::new();
    let mut sizes = Vec::new();

    for path in paths {
        // Prevent duplicate file paths
        if !seen.insert(path.clone()) {
            continue;
        }

        let name = path
            .file_name()
            .ok_or_else(|| {
                "Select a regular file, not a directory.".to_string()
            })?
            .to_string_lossy()
            .into_owned();

        // Read only the file metadata
        let metadata = fs::metadata(&path)
            .map_err(|error| format!("Cannot inspect {name}: {error}"))?;

        // Reject directories and non-regular files
        if !metadata.is_file() {
            return Err(format!(
                "{name} is not a regular file. Choose individual files."
            ));
        }

        let size = metadata.len();

        sizes.push(size);

        files.push(FileMetadata {
            name,
            display_path: path.to_string_lossy().into_owned(),
            size_bytes: size.to_string(),
        });

        accepted.push(path);
    }

    if files.is_empty() {
        return Err("No files selected.".to_string());
    }

    let total_bytes = checked_total(sizes)?.to_string();

    Ok(Selection {
        paths: accepted,
        metadata: SelectionMetadata {
            files,
            total_bytes,
        },
    })
}

impl SelectionState {
    // Prevent duplicate native drag-and-drop events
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

    // Replace previously selected files
    pub fn replace(
        &self,
        paths: Vec<PathBuf>,
    ) -> Result<SelectionMetadata, String> {
        let selection = inspect(paths)?;
        let metadata = selection.metadata.clone();

        *self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())? =
            Some(selection);

        Ok(metadata)
    }

    // Remove selected files from state
    pub fn clear(&self) -> Result<(), String> {
        *self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())? =
            None;

        Ok(())
    }

    // Retrieve currently selected files
    pub fn snapshot(
        &self,
    ) -> Result<Option<SelectionMetadata>, String> {
        let current = self
            .current
            .lock()
            .map_err(|_| "Selection state unavailable.".to_string())?;

        Ok(current
            .as_ref()
            .map(|selection| selection.metadata.clone()))
    }
}

// Unit tests
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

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

    #[test]
    fn duplicate_native_events_are_filtered() {
        let state = SelectionState::default();

        let a = vec![PathBuf::from("a")];
        let b = vec![PathBuf::from("b")];

        assert!(state.accept_drop(&a));
        assert!(!state.accept_drop(&a));
        assert!(state.accept_drop(&b));
    }

    #[test]
    fn exact_byte_accounting_and_overflow() {
        assert_eq!(
            checked_total([1_000_000_000_000, 7]).unwrap(),
            1_000_000_000_007
        );

        assert_eq!(
            checked_total([9_007_199_254_740_993, 1]).unwrap(),
            9_007_199_254_740_994
        );

        assert!(checked_total([u64::MAX, 1]).is_err());
    }

    #[test]
    fn inspect_files_without_reading_contents_and_ignore_duplicate_paths() {
        let dir = temp_dir();

        let a = dir.join("a.txt");
        let b = dir.join("empty.bin");

        fs::File::create(&a)
            .unwrap()
            .write_all(b"hello")
            .unwrap();

        fs::File::create(&b).unwrap();

        let state = SelectionState::default();

        let selected = state
            .replace(vec![a.clone(), b.clone(), a])
            .unwrap();

        assert_eq!(selected.total_bytes, "5");
        assert_eq!(selected.files.len(), 2);
        assert_eq!(selected.files[0].name, "a.txt");
        assert_eq!(selected.files[1].size_bytes, "0");

        // Invalid selections must preserve the previous selection
        assert!(state.replace(vec![dir.clone()]).is_err());

        assert_eq!(
            state.snapshot().unwrap().unwrap().total_bytes,
            "5"
        );

        state.clear().unwrap();

        assert!(state.snapshot().unwrap().is_none());

        fs::remove_dir_all(dir).unwrap();
    }
}