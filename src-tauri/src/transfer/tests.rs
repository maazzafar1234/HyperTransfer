//! End-to-end offline transfer integration tests.
//!
//! Uses real loopback TCP connections and temporary
//! source and destination directories.

use std::fs;

use std::net::{TcpListener, TcpStream};

use std::path::{Path, PathBuf};

use std::sync::atomic::AtomicBool;

use std::thread::{self, JoinHandle};

use uuid::Uuid;

use crate::files::SelectionState;

use crate::protocol::FrameKind;

use crate::protocol::frame::Frame;

use crate::protocol::manifest::{FileEntry, TransferManifest};

use crate::security::SecurityError;

use crate::security::identity::DeviceIdentity;

use crate::security::paths::DestinationDirectory;

use crate::security::session::SessionRole;

use super::{TransferError, TransferResult, TRANSFER_CHUNK_BYTES};

use super::progress::{TransferDirection, TransferPhase, TransferProgress, TransferSnapshot};

use super::source::PreparedTransfer;

use super::transport::TransferConnection;

use super::{receiver, sender};

// ============================================================
// TEMPORARY TEST WORKSPACE
// ============================================================

struct TestWorkspace {
    root: PathBuf,

    source: PathBuf,

    destination: PathBuf,
}

impl TestWorkspace {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("hypertransfer-integration-{}", Uuid::new_v4(),));

        let source = root.join("source");

        let destination = root.join("destination");

        fs::create_dir_all(&source).unwrap();

        fs::create_dir_all(&destination).unwrap();

        Self {
            root,
            source,
            destination,
        }
    }
}

// ============================================================
// CLEAN UP TEST FILES
// ============================================================

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

// ============================================================
// CREATE REAL LOOPBACK TCP CONNECTION
// ============================================================

fn connected_streams() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();

    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();

    let (server, _) = listener.accept().unwrap();

    (client, server)
}

// ============================================================
// PREPARE SOURCE FILES
// ============================================================

fn prepare_files(paths: Vec<PathBuf>) -> PreparedTransfer {
    let selection = SelectionState::default();

    selection.replace(paths).unwrap();

    PreparedTransfer::new(selection.selected_sources().unwrap()).unwrap()
}

// ============================================================
// RECEIVER WORKER RESULT
// ============================================================

type ReceiverWorker = JoinHandle<(TransferResult<()>, TransferSnapshot)>;

// ============================================================
// START AUTHENTICATED TEST RECEIVER
// ============================================================

fn start_test_receiver(destination: &Path) -> (TransferConnection, ReceiverWorker) {
    let sender_identity = DeviceIdentity::generate().unwrap();

    let receiver_identity = DeviceIdentity::generate().unwrap();

    let sender_fp = sender_identity.fingerprint();

    let receiver_fp = receiver_identity.fingerprint();

    let destination = DestinationDirectory::new(destination).unwrap();

    let (client, server) = connected_streams();

    // ========================================================
    // START REAL RECEIVER WORKER
    // ========================================================

    let worker = thread::spawn(move || {
        let progress = TransferProgress::new(TransferDirection::Receive);

        let result = (|| -> TransferResult<()> {
            progress.set_phase(TransferPhase::Authenticating)?;

            let mut connection = TransferConnection::authenticate(
                server,
                SessionRole::Responder,
                &receiver_identity,
                sender_fp,
                progress.cancellation_flag(),
            )?;

            receiver::receive_connected(&mut connection, destination, &progress)
        })();

        if let Err(error) = &result {
            let _ = progress.mark_failed(error);
        }

        let snapshot = progress.snapshot().unwrap();

        (result, snapshot)
    });

    // ========================================================
    // AUTHENTICATE TEST SENDER
    // ========================================================

    let cancellation = AtomicBool::new(false);

    let connection = TransferConnection::authenticate(
        client,
        SessionRole::Initiator,
        &sender_identity,
        receiver_fp,
        &cancellation,
    )
    .unwrap();

    (connection, worker)
}

// ============================================================
// COMPLETE TRANSFER OUTCOME
// ============================================================

struct TransferOutcome {
    sender_result: TransferResult<()>,

    receiver_result: TransferResult<()>,

    sender_progress: TransferSnapshot,

    receiver_progress: TransferSnapshot,
}

// ============================================================
// RUN COMPLETE END-TO-END TRANSFER
// ============================================================

fn run_transfer(paths: Vec<PathBuf>, destination: &Path) -> TransferOutcome {
    let progress = TransferProgress::new(TransferDirection::Send);

    let prepared = prepare_files(paths);

    let (mut connection, worker) = start_test_receiver(destination);

    // ========================================================
    // EXECUTE REAL SENDER PIPELINE
    // ========================================================

    let sender_result = sender::send_connected(&mut connection, &prepared, &progress);

    let sender_progress = progress.snapshot().unwrap();

    // ========================================================
    // WAIT FOR RECEIVER COMPLETION
    // ========================================================

    let (receiver_result, receiver_progress) = worker.join().unwrap();

    TransferOutcome {
        sender_result,
        receiver_result,
        sender_progress,
        receiver_progress,
    }
}

// ============================================================
// CHECK FOR LEFTOVER STAGING FILES
// ============================================================

fn assert_no_staging_files(directory: &Path) {
    let count = fs::read_dir(directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".hypertransfer-")
        })
        .count();

    assert_eq!(count, 0, "Incomplete staging files remain",);
}

// ============================================================
// MANUAL PROTOCOL TRANSFER HELPER
// ============================================================

fn begin_manual_transfer(
    connection: &mut TransferConnection,
    name: &str,
    size: u64,
    cancellation: &AtomicBool,
) -> (TransferManifest, FileEntry) {
    let entry = FileEntry::new(name, size).unwrap();

    let manifest = TransferManifest::new(vec![entry.clone()]).unwrap();

    let frame = Frame::manifest(&manifest).unwrap();

    connection.send_frame(&frame, cancellation).unwrap();

    let acceptance = connection.receive_frame(cancellation).unwrap();

    assert_eq!(acceptance.kind(), FrameKind::Accept);

    assert_eq!(acceptance.read_transfer_id().unwrap(), manifest.transfer_id);

    (manifest, entry)
}

// ============================================================
// TEST 1: REAL MULTI-FILE TRANSMISSION
// ============================================================

#[test]
fn transfers_multiple_files_byte_for_byte() {
    let workspace = TestWorkspace::new();

    let first = workspace.source.join("document.txt");

    let second = workspace.source.join("dataset.bin");

    let empty = workspace.source.join("empty.bin");

    let text = b"HyperTransfer end-to-end transfer test";

    // Generate data larger than two protocol chunks.
    let binary: Vec<u8> = (0..(TRANSFER_CHUNK_BYTES * 2 + 19))
        .map(|index| (index % 251) as u8)
        .collect();

    fs::write(&first, text).unwrap();

    fs::write(&second, &binary).unwrap();

    fs::write(&empty, b"").unwrap();

    let expected_total = (text.len() + binary.len()) as u64;

    // ========================================================
    // RUN ACTUAL FILE TRANSFER
    // ========================================================

    let outcome = run_transfer(vec![first, second, empty], &workspace.destination);

    outcome.sender_result.unwrap();

    outcome.receiver_result.unwrap();

    // ========================================================
    // VERIFY RECEIVED FILE CONTENTS
    // ========================================================

    let received_text = fs::read(workspace.destination.join("document.txt")).unwrap();

    let received_binary = fs::read(workspace.destination.join("dataset.bin")).unwrap();

    let received_empty = fs::read(workspace.destination.join("empty.bin")).unwrap();

    assert_eq!(received_text.as_slice(), text);

    assert_eq!(received_binary, binary);

    assert!(received_empty.is_empty());

    // ========================================================
    // VERIFY FILE DIGESTS
    // ========================================================

    assert_eq!(blake3::hash(&received_binary), blake3::hash(&binary));

    // ========================================================
    // VERIFY SENDER AND RECEIVER PROGRESS
    // ========================================================

    assert_eq!(outcome.sender_progress.phase, TransferPhase::Completed);

    assert_eq!(outcome.receiver_progress.phase, TransferPhase::Completed);

    assert_eq!(
        outcome.sender_progress.transferred_bytes,
        expected_total.to_string()
    );

    assert_eq!(
        outcome.receiver_progress.transferred_bytes,
        expected_total.to_string()
    );

    assert_eq!(outcome.sender_progress.completed_files, 3);

    assert_eq!(outcome.receiver_progress.completed_files, 3);

    assert_eq!(outcome.sender_progress.percentage, 100.0);

    assert_eq!(outcome.receiver_progress.percentage, 100.0);

    assert_no_staging_files(&workspace.destination);
}

// ============================================================
// TEST 2: TRANSFERS IN BOTH DIRECTIONS
// ============================================================

#[test]
fn supports_sending_and_receiving_in_both_directions() {
    let workspace = TestWorkspace::new();

    let outgoing = workspace.source.join("outgoing.bin");

    fs::write(&outgoing, b"First transfer").unwrap();

    let first = run_transfer(vec![outgoing], &workspace.destination);

    first.sender_result.unwrap();

    first.receiver_result.unwrap();

    assert_eq!(
        fs::read(workspace.destination.join("outgoing.bin"),).unwrap(),
        b"First transfer".to_vec()
    );

    // Reverse the source and destination roles.
    let returning = workspace.destination.join("returning.bin");

    fs::write(&returning, b"Return transfer").unwrap();

    let second = run_transfer(vec![returning], &workspace.source);

    second.sender_result.unwrap();

    second.receiver_result.unwrap();

    assert_eq!(
        fs::read(workspace.source.join("returning.bin"),).unwrap(),
        b"Return transfer".to_vec()
    );

    assert_no_staging_files(&workspace.source);

    assert_no_staging_files(&workspace.destination);
}

// ============================================================
// TEST 3: DESTINATION CONFLICT PROTECTION
// ============================================================

#[test]
fn rejects_transfer_when_destination_already_exists() {
    let workspace = TestWorkspace::new();

    let source = workspace.source.join("data.bin");

    let existing = workspace.destination.join("data.bin");

    fs::write(&source, b"New file").unwrap();

    fs::write(&existing, b"Original file").unwrap();

    let outcome = run_transfer(vec![source], &workspace.destination);

    assert!(matches!(
        outcome.sender_result,
        Err(TransferError::PeerRejected)
    ));

    assert!(matches!(
        outcome.receiver_result,
        Err(TransferError::DestinationExists)
    ));

    // Existing destination contents must remain unchanged.
    assert_eq!(fs::read(existing).unwrap(), b"Original file".to_vec());

    assert_eq!(outcome.sender_progress.phase, TransferPhase::Failed);

    assert_eq!(outcome.receiver_progress.phase, TransferPhase::Failed);

    assert_no_staging_files(&workspace.destination);
}

// ============================================================
// TEST 4: INCORRECT BLAKE3 DIGEST
// ============================================================

#[test]
fn receiver_rejects_incorrect_file_digest() {
    let workspace = TestWorkspace::new();

    let (mut connection, worker) = start_test_receiver(&workspace.destination);

    let cancellation = AtomicBool::new(false);

    let data = b"Hello HyperTransfer";

    let (manifest, entry) = begin_manual_transfer(
        &mut connection,
        "corrupt.bin",
        data.len() as u64,
        &cancellation,
    );

    let chunk = Frame::file_chunk(manifest.transfer_id, entry.file_id, 0, data).unwrap();

    connection.send_frame(&chunk, &cancellation).unwrap();

    // Supply a digest that does not match the payload.
    let wrong_digest = *blake3::hash(b"different data").as_bytes();

    let complete = Frame::file_complete(manifest.transfer_id, entry.file_id, wrong_digest).unwrap();

    connection.send_frame(&complete, &cancellation).unwrap();

    let response = connection.receive_frame(&cancellation).unwrap();

    assert_eq!(response.kind(), FrameKind::Reject);

    let (result, progress) = worker.join().unwrap();

    assert!(matches!(
        result,
        Err(TransferError::Security(SecurityError::IntegrityMismatch,))
    ));

    assert_eq!(progress.phase, TransferPhase::Failed);

    // An unverified file must never be published.
    assert!(!workspace.destination.join("corrupt.bin").exists());

    assert_no_staging_files(&workspace.destination);
}

// ============================================================
// TEST 5: CANCEL PARTIAL TRANSFER
// ============================================================

#[test]
fn cancelled_transfer_does_not_publish_partial_file() {
    let workspace = TestWorkspace::new();

    let (mut connection, worker) = start_test_receiver(&workspace.destination);

    let cancellation = AtomicBool::new(false);

    let (manifest, entry) =
        begin_manual_transfer(&mut connection, "partial.bin", 100, &cancellation);

    let chunk = Frame::file_chunk(manifest.transfer_id, entry.file_id, 0, b"Partial data").unwrap();

    connection.send_frame(&chunk, &cancellation).unwrap();

    // Send an authenticated cancellation frame.
    let cancel = Frame::transfer_control(FrameKind::Cancel, manifest.transfer_id).unwrap();

    connection.send_frame(&cancel, &cancellation).unwrap();

    let (result, progress) = worker.join().unwrap();

    assert!(matches!(result, Err(TransferError::Cancelled)));

    assert_eq!(progress.phase, TransferPhase::Cancelled);

    assert!(!workspace.destination.join("partial.bin").exists());

    assert_no_staging_files(&workspace.destination);
}

// ============================================================
// TEST 6: INCORRECT FILE OFFSET
// ============================================================

#[test]
fn rejects_out_of_sequence_file_chunks() {
    let workspace = TestWorkspace::new();

    let (mut connection, worker) = start_test_receiver(&workspace.destination);

    let cancellation = AtomicBool::new(false);

    let (manifest, entry) = begin_manual_transfer(&mut connection, "offset.bin", 10, &cancellation);

    // The first chunk must begin at offset zero.
    let incorrect_chunk =
        Frame::file_chunk(manifest.transfer_id, entry.file_id, 1, b"abc").unwrap();

    connection
        .send_frame(&incorrect_chunk, &cancellation)
        .unwrap();

    let rejection = connection.receive_frame(&cancellation).unwrap();

    assert_eq!(rejection.kind(), FrameKind::Reject);

    let (result, progress) = worker.join().unwrap();

    assert!(matches!(result, Err(TransferError::UnexpectedFrame(_))));

    assert_eq!(progress.phase, TransferPhase::Failed);

    assert!(!workspace.destination.join("offset.bin").exists());

    assert_no_staging_files(&workspace.destination);
}

// ============================================================
// TEST 7: PREMATURE FILE COMPLETION
// ============================================================

#[test]
fn receiver_rejects_incomplete_file_completion() {
    let workspace = TestWorkspace::new();

    let (mut connection, worker) = start_test_receiver(&workspace.destination);

    let cancellation = AtomicBool::new(false);

    let (manifest, entry) =
        begin_manual_transfer(&mut connection, "incomplete.bin", 100, &cancellation);

    let chunk = Frame::file_chunk(manifest.transfer_id, entry.file_id, 0, b"hello").unwrap();

    connection.send_frame(&chunk, &cancellation).unwrap();

    // Announce completion before the full expected
    // file size has been transmitted.
    let completion = Frame::file_complete(
        manifest.transfer_id,
        entry.file_id,
        *blake3::hash(b"hello").as_bytes(),
    )
    .unwrap();

    connection.send_frame(&completion, &cancellation).unwrap();

    let response = connection.receive_frame(&cancellation).unwrap();

    assert_eq!(response.kind(), FrameKind::Reject);

    let (result, progress) = worker.join().unwrap();

    assert!(matches!(result, Err(TransferError::UnexpectedFrame(_))));

    assert_eq!(progress.phase, TransferPhase::Failed);

    assert!(!workspace.destination.join("incomplete.bin").exists());

    assert_no_staging_files(&workspace.destination);
}
