//! Authenticated offline file receiver.

use std::net::TcpStream;

use uuid::Uuid;

use crate::protocol::FrameKind;

use crate::protocol::frame::{FileChunk, Frame};

use crate::protocol::manifest::{FileEntry, TransferManifest};

use crate::security::identity::{DeviceFingerprint, DeviceIdentity};

use crate::security::paths::DestinationDirectory;

use crate::security::integrity::FileDigest;

use super::{TransferError, TransferResult, TRANSFER_ACK_TIMEOUT};

use super::progress::{TransferPhase, TransferProgress};

use super::destination::PreparedDestination;

use super::transport::TransferConnection;

// ============================================================
// RECEIVE AN INCOMING FILE TRANSFER
// ============================================================

pub(crate) fn receive_transfer(
    stream: TcpStream,
    identity: &DeviceIdentity,
    expected_peer: DeviceFingerprint,
    destination: DestinationDirectory,
    progress: &TransferProgress,
) -> TransferResult<()> {
    let result = (|| -> TransferResult<()> {
        progress.check_cancelled()?;

        // ====================================================
        // AUTHENTICATE INCOMING DEVICE
        // ====================================================

        progress.set_phase(TransferPhase::Authenticating)?;

        let mut connection = TransferConnection::accept(
            stream,
            identity,
            expected_peer,
            progress.cancellation_flag(),
        )?;

        // ====================================================
        // RECEIVE FILES OVER SECURE CONNECTION
        // ====================================================

        receive_connected(&mut connection, destination, progress)
    })();

    if let Err(error) = &result {
        let _ = progress.mark_failed(error);
    }

    result
}

// ============================================================
// RECEIVE OVER AUTHENTICATED CONNECTION
// ============================================================

pub(super) fn receive_connected(
    connection: &mut TransferConnection,
    destination: DestinationDirectory,
    progress: &TransferProgress,
) -> TransferResult<()> {
    let result = run_receiver(connection, destination, progress);

    if let Err(error) = &result {
        let _ = progress.mark_failed(error);
    }

    // Close the connection after completion, failure
    // or cancellation.
    connection.close();

    result
}

// ============================================================
// MAIN RECEIVER PIPELINE
// ============================================================

fn run_receiver(
    connection: &mut TransferConnection,
    destination: DestinationDirectory,
    progress: &TransferProgress,
) -> TransferResult<()> {
    progress.check_cancelled()?;

    progress.set_phase(TransferPhase::Authenticating)?;

    progress.set_phase(TransferPhase::Negotiating)?;

    // ========================================================
    // RECEIVE TRANSFER MANIFEST
    // ========================================================

    let manifest_frame = connection.receive_frame(progress.cancellation_flag())?;

    if manifest_frame.kind() != FrameKind::Manifest {
        return Err(TransferError::UnexpectedFrame("Expected transfer manifest"));
    }

    // Parse and validate remote metadata.
    let manifest = manifest_frame.read_manifest()?;

    let transfer_id = manifest.transfer_id;

    // ========================================================
    // INITIALIZE RECEIVER PROGRESS
    // ========================================================

    progress.set_manifest(&manifest)?;

    // ========================================================
    // PREPARE LOCAL DESTINATION
    // ========================================================

    let result = (|| -> TransferResult<()> {
        // The destination directory is selected locally
        // by the receiver, never supplied by the sender.
        let prepared = PreparedDestination::new(destination, &manifest)?;

        // ====================================================
        // ACCEPT TRANSFER
        // ====================================================

        let acceptance = Frame::transfer_control(FrameKind::Accept, transfer_id)?;

        connection.send_frame(&acceptance, progress.cancellation_flag())?;

        progress.set_phase(TransferPhase::Transferring)?;

        // ====================================================
        // RECEIVE ALL FILES
        // ====================================================

        receive_files(connection, &manifest, &prepared, progress)?;

        // ====================================================
        // FINAL TRANSFER VERIFICATION
        // ====================================================

        progress.set_phase(TransferPhase::Verifying)?;

        let completion = connection
            .receive_frame_with_timeout(TRANSFER_ACK_TIMEOUT, progress.cancellation_flag())?;

        expect_transfer_complete(&completion, transfer_id)?;

        // ====================================================
        // SEND FINAL TRANSFER ACKNOWLEDGEMENT
        // ====================================================

        let acknowledgement = Frame::transfer_control(FrameKind::TransferAck, transfer_id)?;

        connection.send_frame(&acknowledgement, progress.cancellation_flag())?;

        // Complete the receiver only after all files
        // have been verified and finalized.
        progress.mark_completed()?;

        Ok(())
    })();

    // ========================================================
    // REPORT RECEIVER-SIDE FAILURE
    // ========================================================

    if let Err(error) = &result {
        try_send_rejection(connection, transfer_id, error, progress);
    }

    result
}

// ============================================================
// RECEIVE ALL FILES IN MANIFEST ORDER
// ============================================================

fn receive_files(
    connection: &mut TransferConnection,
    manifest: &TransferManifest,
    destination: &PreparedDestination,
    progress: &TransferProgress,
) -> TransferResult<()> {
    for entry in &manifest.files {
        progress.check_cancelled()?;

        receive_file(
            connection,
            manifest.transfer_id,
            entry,
            destination,
            progress,
        )?;
    }

    Ok(())
}

// ============================================================
// RECEIVE ONE FILE
// ============================================================

fn receive_file(
    connection: &mut TransferConnection,
    transfer_id: Uuid,
    entry: &FileEntry,
    destination: &PreparedDestination,
    progress: &TransferProgress,
) -> TransferResult<()> {
    progress.check_cancelled()?;

    // ========================================================
    // CREATE TEMPORARY STAGING FILE
    // ========================================================

    let mut writer = destination.begin_file(entry)?;

    progress.begin_file(entry)?;

    // ========================================================
    // RECEIVE FILE FRAMES
    // ========================================================

    loop {
        progress.check_cancelled()?;

        let frame = connection.receive_frame(progress.cancellation_flag())?;

        // Handle authenticated cancellation or rejection.
        check_peer_abort(&frame, transfer_id)?;

        match frame.kind() {
            // ================================================
            // RECEIVE FILE CHUNK
            // ================================================
            FrameKind::FileChunk => {
                let chunk = frame.read_chunk()?;

                validate_file_chunk(&chunk, transfer_id, entry)?;

                // Require strictly sequential offsets.
                if chunk.offset != writer.offset() {
                    return Err(TransferError::UnexpectedFrame(
                        "Incoming chunk offset is out of sequence",
                    ));
                }

                // Write plaintext bytes to the staging file
                // and update the file's integrity hash.
                writer.write_chunk(chunk.offset, chunk.data, progress.cancellation_flag())?;

                // Update progress only after a successful
                // write to the receiver's staging file.
                progress.advance(chunk.data.len() as u64)?;
            }

            // ================================================
            // RECEIVE FILE COMPLETION
            // ================================================
            FrameKind::FileComplete => {
                let digest = validate_file_completion(&frame, transfer_id, entry.file_id)?;

                if writer.remaining_bytes() != 0 {
                    return Err(TransferError::UnexpectedFrame(
                        "Sender completed an incomplete file",
                    ));
                }

                // ============================================
                // VERIFY AND FINALIZE THE RECEIVED FILE
                // ============================================

                writer.finish(&digest, progress.cancellation_flag())?;

                progress.complete_file()?;

                // ============================================
                // ACKNOWLEDGE VERIFIED FILE
                // ============================================

                let acknowledgement = Frame::file_ack(transfer_id, entry.file_id)?;

                connection.send_frame(&acknowledgement, progress.cancellation_flag())?;

                // File has been successfully received.
                return Ok(());
            }

            // ================================================
            // REJECT UNEXPECTED MESSAGE TYPE
            // ================================================
            _ => {
                return Err(TransferError::UnexpectedFrame(
                    "Unexpected message during file streaming",
                ));
            }
        }
    }
}

// ============================================================
// VALIDATE INCOMING FILE CHUNK
// ============================================================

fn validate_file_chunk(
    chunk: &FileChunk<'_>,
    transfer_id: Uuid,
    entry: &FileEntry,
) -> TransferResult<()> {
    // ========================================================
    // VERIFY TRANSFER IDENTIFIER
    // ========================================================

    if chunk.transfer_id != transfer_id {
        return Err(TransferError::UnexpectedFrame(
            "File chunk transfer identifier mismatch",
        ));
    }

    // ========================================================
    // VERIFY FILE IDENTIFIER
    // ========================================================

    if chunk.file_id != entry.file_id {
        return Err(TransferError::UnexpectedFrame(
            "File chunk identifier mismatch",
        ));
    }

    // ========================================================
    // VERIFY FILE SIZE BOUNDARY
    // ========================================================

    chunk.validate_range(entry.size_bytes)?;

    Ok(())
}

// ============================================================
// VALIDATE FILE COMPLETION
// ============================================================

fn validate_file_completion(
    frame: &Frame,
    transfer_id: Uuid,
    file_id: Uuid,
) -> TransferResult<FileDigest> {
    if frame.kind() != FrameKind::FileComplete {
        return Err(TransferError::UnexpectedFrame(
            "Expected file completion frame",
        ));
    }

    let (received_transfer_id, received_file_id, digest) = frame.read_file_complete()?;

    if received_transfer_id != transfer_id {
        return Err(TransferError::UnexpectedFrame(
            "File completion transfer identifier mismatch",
        ));
    }

    if received_file_id != file_id {
        return Err(TransferError::UnexpectedFrame(
            "File completion identifier mismatch",
        ));
    }

    Ok(digest)
}

// ============================================================
// HANDLE PEER CANCELLATION OR REJECTION
// ============================================================

fn check_peer_abort(frame: &Frame, transfer_id: Uuid) -> TransferResult<()> {
    match frame.kind() {
        FrameKind::Cancel => {
            let received_id = frame.read_transfer_id()?;

            if received_id != transfer_id {
                return Err(TransferError::UnexpectedFrame(
                    "Cancellation transfer identifier mismatch",
                ));
            }

            Err(TransferError::Cancelled)
        }

        FrameKind::Reject => {
            let received_id = frame.read_transfer_id()?;

            if received_id != transfer_id {
                return Err(TransferError::UnexpectedFrame(
                    "Rejection transfer identifier mismatch",
                ));
            }

            Err(TransferError::PeerRejected)
        }

        _ => Ok(()),
    }
}

// ============================================================
// VALIDATE FINAL TRANSFER COMPLETION
// ============================================================

fn expect_transfer_complete(frame: &Frame, transfer_id: Uuid) -> TransferResult<()> {
    check_peer_abort(frame, transfer_id)?;

    if frame.kind() != FrameKind::TransferComplete {
        return Err(TransferError::UnexpectedFrame(
            "Expected transfer completion message",
        ));
    }

    let received_id = frame.read_transfer_id()?;

    if received_id != transfer_id {
        return Err(TransferError::UnexpectedFrame(
            "Final transfer identifier mismatch",
        ));
    }

    Ok(())
}

// ============================================================
// BEST-EFFORT ERROR NOTIFICATION
// ============================================================

fn try_send_rejection(
    connection: &mut TransferConnection,
    transfer_id: Uuid,
    error: &TransferError,
    progress: &TransferProgress,
) {
    // Do not send additional messages after cancellation,
    // peer rejection or a closed encrypted session.
    if connection.is_closed()
        || progress.is_cancelled()
        || matches!(
            error,
            TransferError::Cancelled | TransferError::PeerRejected
        )
    {
        return;
    }

    // Only send the generic rejection message.
    //
    // Local filesystem paths and detailed internal
    // errors must not be disclosed to the remote peer.
    let Ok(frame) = Frame::transfer_control(FrameKind::Reject, transfer_id) else {
        return;
    };

    let _ = connection.send_frame(&frame, progress.cancellation_flag());
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    // ========================================================
    // TEST 1: VALID INCOMING CHUNK
    // ========================================================

    #[test]
    fn accepts_valid_file_chunk() {
        let transfer_id = Uuid::new_v4();

        let entry = FileEntry::new("dataset.bin", 100).unwrap();

        let frame = Frame::file_chunk(transfer_id, entry.file_id, 0, &[42_u8; 50]).unwrap();

        let chunk = frame.read_chunk().unwrap();

        assert!(validate_file_chunk(&chunk, transfer_id, &entry,).is_ok());
    }

    // ========================================================
    // TEST 2: WRONG TRANSFER IDENTIFIER
    // ========================================================

    #[test]
    fn rejects_chunk_from_another_transfer() {
        let transfer_id = Uuid::new_v4();

        let entry = FileEntry::new("dataset.bin", 100).unwrap();

        let frame = Frame::file_chunk(Uuid::new_v4(), entry.file_id, 0, &[42_u8; 50]).unwrap();

        let chunk = frame.read_chunk().unwrap();

        assert!(matches!(
            validate_file_chunk(&chunk, transfer_id, &entry,),
            Err(TransferError::UnexpectedFrame(_))
        ));
    }

    // ========================================================
    // TEST 3: WRONG FILE IDENTIFIER
    // ========================================================

    #[test]
    fn rejects_chunk_for_another_file() {
        let transfer_id = Uuid::new_v4();

        let entry = FileEntry::new("dataset.bin", 100).unwrap();

        let frame = Frame::file_chunk(transfer_id, Uuid::new_v4(), 0, &[42_u8; 50]).unwrap();

        let chunk = frame.read_chunk().unwrap();

        assert!(validate_file_chunk(&chunk, transfer_id, &entry,).is_err());
    }

    // ========================================================
    // TEST 4: FILE SIZE BOUNDARY
    // ========================================================

    #[test]
    fn rejects_chunk_exceeding_manifest_file_size() {
        let transfer_id = Uuid::new_v4();

        let entry = FileEntry::new("dataset.bin", 100).unwrap();

        let frame = Frame::file_chunk(transfer_id, entry.file_id, 90, &[42_u8; 20]).unwrap();

        let chunk = frame.read_chunk().unwrap();

        assert!(validate_file_chunk(&chunk, transfer_id, &entry,).is_err());
    }

    // ========================================================
    // TEST 5: VALID FILE COMPLETION
    // ========================================================

    #[test]
    fn validates_file_completion_digest() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let digest = *blake3::hash(b"HyperTransfer").as_bytes();

        let frame = Frame::file_complete(transfer_id, file_id, digest).unwrap();

        let received = validate_file_completion(&frame, transfer_id, file_id).unwrap();

        assert_eq!(received, digest);
    }

    // ========================================================
    // TEST 6: WRONG FILE COMPLETION
    // ========================================================

    #[test]
    fn rejects_completion_for_another_file() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let frame = Frame::file_complete(transfer_id, Uuid::new_v4(), [0_u8; 32]).unwrap();

        assert!(validate_file_completion(&frame, transfer_id, file_id,).is_err());
    }

    // ========================================================
    // TEST 7: VALID FINAL TRANSFER COMPLETION
    // ========================================================

    #[test]
    fn accepts_matching_transfer_completion() {
        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::TransferComplete, transfer_id).unwrap();

        assert!(expect_transfer_complete(&frame, transfer_id,).is_ok());
    }

    // ========================================================
    // TEST 8: INVALID FINAL TRANSFER IDENTIFIER
    // ========================================================

    #[test]
    fn rejects_incorrect_final_transfer_identifier() {
        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::TransferComplete, Uuid::new_v4()).unwrap();

        assert!(expect_transfer_complete(&frame, transfer_id,).is_err());
    }

    // ========================================================
    // TEST 9: SENDER CANCELLATION
    // ========================================================

    #[test]
    fn handles_authenticated_sender_cancellation() {
        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::Cancel, transfer_id).unwrap();

        assert!(matches!(
            check_peer_abort(&frame, transfer_id,),
            Err(TransferError::Cancelled)
        ));
    }
}
