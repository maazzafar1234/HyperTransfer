//! Safe destination path validation and staging file creation.

use std::fs::{self, File, OpenOptions};
use std::path::{Component, Path, PathBuf};

use uuid::Uuid;

use super::{SecurityError, SecurityResult};

use crate::protocol::MAX_FILE_NAME_BYTES;

// ==========================================
// INTERNAL STAGING PREFIX
// ==========================================

const STAGING_PREFIX: &str = ".hypertransfer-";

// ==========================================
// DESTINATION FILENAME VALIDATION
// ==========================================

pub fn validate_destination_name(name: &str) -> SecurityResult<()> {
    // Reject empty filenames.
    if name.trim().is_empty() {
        return Err(SecurityError::InvalidPath("File name cannot be empty"));
    }

    // Verify maximum filename length.
    if name.len() > MAX_FILE_NAME_BYTES {
        return Err(SecurityError::InvalidPath(
            "File name exceeds maximum supported length",
        ));
    }

    // Reject directory references.
    if name == "." || name == ".." {
        return Err(SecurityError::InvalidPath(
            "Relative directory references are prohibited",
        ));
    }

    // Reject invalid or dangerous characters.
    if name.chars().any(|character| {
        character.is_control()
            || matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
    }) {
        return Err(SecurityError::InvalidPath(
            "File name contains prohibited characters",
        ));
    }

    // Reject ambiguous filename spacing.
    if name.starts_with(' ') || name.ends_with(' ') || name.ends_with('.') {
        return Err(SecurityError::InvalidPath(
            "File name contains invalid leading or trailing characters",
        ));
    }

    // Reserve internal temporary filenames.
    if name.to_ascii_lowercase().starts_with(STAGING_PREFIX) {
        return Err(SecurityError::InvalidPath(
            "File name uses a reserved HyperTransfer prefix",
        ));
    }

    // Reject Windows reserved device names.
    if is_reserved_windows_name(name) {
        return Err(SecurityError::InvalidPath(
            "Operating system reserved file name",
        ));
    }

    // Require exactly one normal path component.
    let mut components = Path::new(name).components();

    match components.next() {
        Some(Component::Normal(_)) if components.next().is_none() => {}

        _ => {
            return Err(SecurityError::InvalidPath(
                "Only a single file name is permitted",
            ));
        }
    }

    Ok(())
}

// ==========================================
// WINDOWS RESERVED NAME VALIDATION
// ==========================================

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();

    // Standard reserved device names.
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }

    // Reject reserved communication and printer
    // device names, including superscript aliases.
    for prefix in ["COM", "LPT"] {
        if let Some(suffix) = stem.strip_prefix(prefix) {
            if matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            ) {
                return true;
            }
        }
    }

    false
}

// ==========================================
// DESTINATION DIRECTORY
// ==========================================

#[derive(Debug, Clone)]
pub struct DestinationDirectory {
    root: PathBuf,
}

impl DestinationDirectory {
    // The root must be chosen locally by the receiver.
    // Never accept the destination root from a remote peer.
    pub fn new(directory: impl AsRef<Path>) -> SecurityResult<Self> {
        let root = fs::canonicalize(directory.as_ref())?;

        let metadata = fs::metadata(&root)?;

        if !metadata.is_dir() {
            return Err(SecurityError::InvalidPath(
                "Destination must be an existing directory",
            ));
        }

        Ok(Self { root })
    }

    // Return the approved destination directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    // Construct the intended final destination path.
    //
    // This does not create or overwrite any file.
    pub fn destination_path(&self, name: &str) -> SecurityResult<PathBuf> {
        validate_destination_name(name)?;

        Ok(self.root.join(name))
    }

    // ==========================================
    // CREATE NEW STAGING FILE
    // ==========================================

    pub fn create_staging_file(
        &self,
        transfer_id: Uuid,
        file_id: Uuid,
    ) -> SecurityResult<StagedFile> {
        // Never use a remote-supplied filename for
        // the temporary file.
        let name = staging_file_name(transfer_id, file_id)?;

        let path = self.root.join(name);

        let mut options = OpenOptions::new();

        options.read(true).write(true).create_new(true);

        // Restrict permissions on Unix platforms.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;

            options.mode(0o600);
        }

        // Fails safely if the path already exists.
        let file = options.open(&path)?;

        Ok(StagedFile { path, file })
    }
}

// ==========================================
// STAGING FILE NAME
// ==========================================

fn staging_file_name(transfer_id: Uuid, file_id: Uuid) -> SecurityResult<String> {
    if transfer_id.is_nil() || file_id.is_nil() {
        return Err(SecurityError::InvalidIdentity(
            "Transfer and file identifiers must be valid",
        ));
    }

    Ok(format!(
        "{}{}-{}.part",
        STAGING_PREFIX, transfer_id, file_id,
    ))
}

// ==========================================
// STAGING FILE STRUCTURE
// ==========================================

#[derive(Debug)]
pub struct StagedFile {
    path: PathBuf,

    file: File,
}

impl StagedFile {
    // Return the temporary file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    // Return the open file handle for streaming.
    pub fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    // Transfer file ownership to the transfer engine.
    pub fn into_parts(self) -> (PathBuf, File) {
        (self.path, self.file)
    }
}

// ==========================================
// UNIT TESTS
// ==========================================

#[cfg(test)]
mod tests {

    use super::*;

    use std::io::Write;

    // Temporary test directory.
    struct TestDirectory {
        path: PathBuf,
    }

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("hypertransfer-test-{}", Uuid::new_v4()));

            fs::create_dir(&path).unwrap();

            Self { path }
        }
    }

    // Automatically clean up test files.
    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    // TEST 1: Accept valid portable filenames.
    #[test]
    fn accepts_valid_file_names() {
        let valid_names = [
            "backup.zip",
            "Project Report.pdf",
            "dataset.bin",
            "photo.png",
            "video.mp4",
            "दस्तावेज़.pdf",
            "résumé.pdf",
        ];

        for name in valid_names {
            assert!(
                validate_destination_name(name).is_ok(),
                "Unexpected invalid filename: {}",
                name,
            );
        }
    }

    // TEST 2: Reject unsafe paths.
    #[test]
    fn rejects_unsafe_file_names() {
        let invalid_names = [
            "",
            ".",
            "..",
            "../secret.txt",
            "../../system.txt",
            "/etc/passwd",
            "C:\\Windows\\system.ini",
            "folder/file.txt",
            "file?.txt",
            "file.txt ",
            " file.txt",
            "file.txt.",
            "file.txt\0",
            ".hypertransfer-example.part",
        ];

        for name in invalid_names {
            assert!(
                validate_destination_name(name).is_err(),
                "Unexpected valid filename: {:?}",
                name,
            );
        }

        let oversized_name = "a".repeat(MAX_FILE_NAME_BYTES + 1);

        assert!(validate_destination_name(&oversized_name).is_err());
    }

    // TEST 3: Reject reserved operating system names.
    #[test]
    fn rejects_reserved_windows_names() {
        let invalid_names = [
            "CON",
            "con.txt",
            "NUL.txt",
            "PRN.pdf",
            "AUX.bin",
            "COM1.txt",
            "COM9",
            "LPT1.txt",
            "LPT9",
            "COM¹.txt",
            "LPT².txt",
            "CONIN$",
            "CONOUT$",
        ];

        for name in invalid_names {
            assert!(validate_destination_name(name).is_err());
        }
    }

    // TEST 4: Verify destination path creation.
    #[test]
    fn creates_path_inside_approved_directory() {
        let temporary = TestDirectory::new();

        let destination = DestinationDirectory::new(&temporary.path).unwrap();

        let path = destination.destination_path("report.pdf").unwrap();

        assert_eq!(path, destination.root().join("report.pdf"),);

        assert!(destination.destination_path("../outside.txt").is_err());
    }

    // TEST 5: Reject non-directory destinations.
    #[test]
    fn rejects_file_as_destination_directory() {
        let temporary = TestDirectory::new();

        let path = temporary.path.join("file.txt");

        fs::write(&path, b"test").unwrap();

        assert!(DestinationDirectory::new(&path).is_err());
    }

    // TEST 6: Prevent temporary file overwrites.
    #[test]
    fn staging_files_are_created_exclusively() {
        let temporary = TestDirectory::new();

        let destination = DestinationDirectory::new(&temporary.path).unwrap();

        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let mut staging = destination
            .create_staging_file(transfer_id, file_id)
            .unwrap();

        staging.file_mut().write_all(b"original data").unwrap();

        let path = staging.path().to_path_buf();

        drop(staging);

        // A second creation attempt must fail.
        assert!(destination
            .create_staging_file(transfer_id, file_id,)
            .is_err());

        // Existing data must remain unchanged.
        assert_eq!(fs::read(&path).unwrap(), b"original data",);
    }

    // TEST 7: Reject invalid staging identifiers.
    #[test]
    fn rejects_empty_staging_identifiers() {
        let temporary = TestDirectory::new();

        let destination = DestinationDirectory::new(&temporary.path).unwrap();

        assert!(destination
            .create_staging_file(Uuid::nil(), Uuid::new_v4(),)
            .is_err());

        assert!(destination
            .create_staging_file(Uuid::new_v4(), Uuid::nil(),)
            .is_err());
    }

    // TEST 8: Reject an existing symbolic link.
    // Runs on macOS and Linux.
    #[cfg(unix)]
    #[test]
    fn staging_does_not_follow_existing_symlinks() {
        use std::os::unix::fs::symlink;

        let temporary = TestDirectory::new();

        let destination = DestinationDirectory::new(&temporary.path).unwrap();

        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let original = temporary.path.join("original.txt");

        fs::write(&original, b"protected data").unwrap();

        let staging_name = staging_file_name(transfer_id, file_id).unwrap();

        let staging_path = destination.root().join(staging_name);

        symlink(&original, &staging_path).unwrap();

        assert!(destination
            .create_staging_file(transfer_id, file_id,)
            .is_err());

        assert_eq!(fs::read(&original).unwrap(), b"protected data",);
    }
}
