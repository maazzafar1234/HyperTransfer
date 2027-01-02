//! High-speed authenticated file sender.

use std::net::SocketAddrV4;

use uuid::Uuid;

use crate::protocol::FrameKind;

use crate::protocol::frame::Frame;

use crate::security::identity::{DeviceFingerprint, DeviceIdentity};

use super::{TransferError, TransferResult, TRANSFER_ACK_TIMEOUT, TRANSFER_CHUNK_BYTES};

use super::progress::{TransferPhase, TransferProgress};

use super::source::{PreparedSource, PreparedTransfer};

use super::transport::TransferConnection;

// ============================================================
// START OUTBOUND FILE TRANSFER
// ============================================================

pub(crate) fn send_transfer(
    endpoint: SocketAddrV4,
    identity: &DeviceIdentity,
    expected_peer: DeviceFingerprint,
    prepared: &PreparedTransfer,
    progress: &TransferProgress,
) -> TransferResult<()> {
    let result = (|| -> TransferResult<()> {
        progress.check_cancelled()?;

        // ====================================================
        // CONNECTION AND AUTHENTICATION
        // ====================================================

        progress.set_phase(TransferPhase::Authenticating)?;

        let mut connection = TransferConnection::connect(
            endpoint,
            identity,
            expected_peer,
            progress.cancellation_flag(),
        )?;

        // ====================================================
        // START AUTHENTICATED STREAMING
        // ====================================================

        send_connected(&mut connection, prepared, progress)
    })();

    // Record connection or transfer failure.
    if let Err(error) = &result {
        let _ = progress.mark_failed(error);
    }

    result
}

// ============================================================
// TRANSFER OVER AN AUTHENTICATED CONNECTION
// ============================================================

pub(super) fn send_connected(
    connection: &mut TransferConnection,
    prepared: &PreparedTransfer,
    progress: &TransferProgress,
) -> TransferResult<()> {
    let result = run_sender(connection, prepared, progress);

    if let Err(error) = &result {
        let _ = progress.mark_failed(error);
    }

    // The session is not reused after transfer completion,
    // cancellation or failure.
    connection.close();

    result
}

// ============================================================
// MAIN SENDER PIPELINE
// ============================================================

fn run_sender(
    connection: &mut TransferConnection,
    prepared: &PreparedTransfer,
    progress: &TransferProgress,
) -> TransferResult<()> {
    progress.check_cancelled()?;

    progress.set_phase(TransferPhase::Authenticating)?;

    progress.set_phase(TransferPhase::Negotiating)?;

    let manifest = prepared.manifest();

    let transfer_id = manifest.transfer_id;

    // ========================================================
    // INITIALIZE TRANSFER PROGRESS
    // ========================================================

    progress.set_manifest(manifest)?;

    // ========================================================
    // SEND TRANSFER MANIFEST
    // ========================================================

    let manifest_frame = Frame::manifest(manifest)?;

    connection.send_frame(&manifest_frame, progress.cancellation_flag())?;

    // ========================================================
    // WAIT FOR RECEIVER ACCEPTANCE
    // ========================================================

    let response = connection
        .receive_frame_with_timeout(TRANSFER_ACK_TIMEOUT, progress.cancellation_flag())?;

    expect_control_frame(&response, FrameKind::Accept, transfer_id)?;

    // ========================================================
    // BEGIN FILE STREAMING
    // ========================================================

    progress.set_phase(TransferPhase::Transferring)?;

    // Allocate one reusable source chunk buffer.
    //
    // The complete source file is never loaded into memory.
    let mut buffer = vec![0_u8; TRANSFER_CHUNK_BYTES];

    // ========================================================
    // STREAM EVERY FILE IN THE MANIFEST
    // ========================================================

    for source in prepared.files() {
        progress.check_cancelled()?;

        send_file(connection, transfer_id, source, &mut buffer, progress)?;
    }

    // ========================================================
    // FINAL TRANSFER VERIFICATION
    // ========================================================

    progress.set_phase(TransferPhase::Verifying)?;

    progress.check_cancelled()?;

    // Inform the receiver that all files have
    // been transmitted and acknowledged.
    let completion = Frame::transfer_control(FrameKind::TransferComplete, transfer_id)?;

    connection.send_frame(&completion, progress.cancellation_flag())?;

    // ========================================================
    // WAIT FOR FINAL TRANSFER ACKNOWLEDGEMENT
    // ========================================================

    let acknowledgement = connection
        .receive_frame_with_timeout(TRANSFER_ACK_TIMEOUT, progress.cancellation_flag())?;

    expect_control_frame(&acknowledgement, FrameKind::TransferAck, transfer_id)?;

    // Only mark the transfer complete after receiving
    // the authenticated final acknowledgement.
    progress.mark_completed()?;

    Ok(())
}

// ============================================================
// SEND INDIVIDUAL FILE
// ============================================================

fn send_file(
    connection: &mut TransferConnection,
    transfer_id: Uuid,
    source: &PreparedSource,
    buffer: &mut [u8],
    progress: &TransferProgress,
) -> TransferResult<()> {
    progress.check_cancelled()?;

    let entry = source.entry();

    // ========================================================
    // OPEN VERIFIED SOURCE FILE
    // ========================================================

    let mut reader = source.open()?;

    progress.begin_file(entry)?;

    // ========================================================
    // STREAM FILE CONTENTS
    // ========================================================

    loop {
        progress.check_cancelled()?;

        // Capture the offset before reading the next chunk.
        let offset = reader.offset();

        let bytes_read = reader.read_chunk(buffer, progress.cancellation_flag())?;

        // Expected end of file.
        if bytes_read == 0 {
            break;
        }

        // ====================================================
        // CONSTRUCT FILE CHUNK FRAME
        // ====================================================

        let frame = Frame::file_chunk(transfer_id, entry.file_id, offset, &buffer[..bytes_read])?;

        // ====================================================
        // ENCRYPT AND TRANSMIT
        // ====================================================

        connection.send_frame(&frame, progress.cancellation_flag())?;

        // Update progress only after the complete encrypted
        // record has been submitted to the TCP connection.
        //
        // This does not yet mean the destination file
        // has been verified or finalized.
        progress.advance(bytes_read as u64)?;
    }

    // ========================================================
    // COMPLETE SOURCE INTEGRITY HASH
    // ========================================================

    if reader.remaining_bytes() != 0 {
        return Err(TransferError::FileChanged);
    }

    let digest = reader.finish(progress.cancellation_flag())?;

    // ========================================================
    // SEND FILE COMPLETION AND BLAKE3 DIGEST
    // ========================================================

    let completion = Frame::file_complete(transfer_id, entry.file_id, digest)?;

    connection.send_frame(&completion, progress.cancellation_flag())?;

    // ========================================================
    // WAIT FOR VERIFIED FILE ACKNOWLEDGEMENT
    // ========================================================

    let acknowledgement = connection
        .receive_frame_with_timeout(TRANSFER_ACK_TIMEOUT, progress.cancellation_flag())?;

    expect_file_ack(&acknowledgement, transfer_id, entry.file_id)?;

    // Record the file as completed only after
    // the receiver confirms successful verification.
    progress.complete_file()?;

    Ok(())
}

// ============================================================
// RECEIVER REJECTION AND CANCELLATION
// ============================================================

fn check_peer_abort(frame: &Frame, transfer_id: Uuid) -> TransferResult<()> {
    match frame.kind() {
        FrameKind::Reject => {
            let received_id = frame.read_transfer_id()?;

            if received_id != transfer_id {
                return Err(TransferError::UnexpectedFrame(
                    "Rejection transfer identifier mismatch",
                ));
            }

            Err(TransferError::PeerRejected)
        }

        FrameKind::Cancel => {
            let received_id = frame.read_transfer_id()?;

            if received_id != transfer_id {
                return Err(TransferError::UnexpectedFrame(
                    "Cancellation transfer identifier mismatch",
                ));
            }

            Err(TransferError::Cancelled)
        }

        _ => Ok(()),
    }
}

// ============================================================
// VALIDATE TRANSFER CONTROL RESPONSE
// ============================================================

fn expect_control_frame(
    frame: &Frame,
    expected_kind: FrameKind,
    transfer_id: Uuid,
) -> TransferResult<()> {
    check_peer_abort(frame, transfer_id)?;

    if frame.kind() != expected_kind {
        return Err(TransferError::UnexpectedFrame(
            "Unexpected transfer control response",
        ));
    }

    let received_id = frame.read_transfer_id()?;

    if received_id != transfer_id {
        return Err(TransferError::UnexpectedFrame(
            "Transfer identifier mismatch",
        ));
    }

    Ok(())
}

// ============================================================
// VALIDATE FILE ACKNOWLEDGEMENT
// ============================================================

fn expect_file_ack(frame: &Frame, transfer_id: Uuid, file_id: Uuid) -> TransferResult<()> {
    check_peer_abort(frame, transfer_id)?;

    if frame.kind() != FrameKind::FileAck {
        return Err(TransferError::UnexpectedFrame(
            "Expected file acknowledgement",
        ));
    }

    let (received_transfer_id, received_file_id) = frame.read_file_ack()?;

    if received_transfer_id != transfer_id {
        return Err(TransferError::UnexpectedFrame(
            "File acknowledgement transfer identifier mismatch",
        ));
    }

    if received_file_id != file_id {
        return Err(TransferError::UnexpectedFrame(
            "File acknowledgement file identifier mismatch",
        ));
    }

    Ok(())
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    // ========================================================
    // TEST 1: VALID RECEIVER ACCEPTANCE
    // ========================================================

    #[test]
    fn accepts_matching_transfer_response() {
        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::Accept, transfer_id).unwrap();

        assert!(expect_control_frame(&frame, FrameKind::Accept, transfer_id,).is_ok());
    }

    // ========================================================
    // TEST 2: INCORRECT TRANSFER IDENTIFIER
    // ========================================================

    #[test]
    fn rejects_incorrect_transfer_identifier() {
        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::Accept, Uuid::new_v4()).unwrap();

        assert!(matches!(
            expect_control_frame(&frame, FrameKind::Accept, transfer_id,),
            Err(TransferError::UnexpectedFrame(_))
        ));
    }

    // ========================================================
    // TEST 3: RECEIVER REJECTION
    // ========================================================

    #[test]
    fn handles_receiver_rejection() {
        let transfer_id = Uuid::new_v4();

        let rejection = Frame::transfer_control(FrameKind::Reject, transfer_id).unwrap();

        assert!(matches!(
            expect_control_frame(&rejection, FrameKind::Accept, transfer_id,),
            Err(TransferError::PeerRejected)
        ));
    }

    // ========================================================
    // TEST 4: RECEIVER CANCELLATION
    // ========================================================

    #[test]
    fn handles_receiver_cancellation() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let cancellation = Frame::transfer_control(FrameKind::Cancel, transfer_id).unwrap();

        assert!(matches!(
            expect_file_ack(&cancellation, transfer_id, file_id,),
            Err(TransferError::Cancelled)
        ));
    }

    // ========================================================
    // TEST 5: VALID FILE ACKNOWLEDGEMENT
    // ========================================================

    #[test]
    fn accepts_matching_file_acknowledgement() {
        let transfer_id = Uuid::new_v4();

        let file_id = Uuid::new_v4();

        let acknowledgement = Frame::file_ack(transfer_id, file_id).unwrap();

        assert!(expect_file_ack(&acknowledgement, transfer_id, file_id,).is_ok());
    }

    // ========================================================
    // TEST 6: WRONG FILE ACKNOWLEDGEMENT
    // ========================================================

    #[test]
    fn rejects_acknowledgement_for_a_different_file() {
        let transfer_id = Uuid::new_v4();

        let expected_file = Uuid::new_v4();

        let acknowledgement = Frame::file_ack(transfer_id, Uuid::new_v4()).unwrap();

        assert!(matches!(
            expect_file_ack(&acknowledgement, transfer_id, expected_file,),
            Err(TransferError::UnexpectedFrame(_))
        ));
    }

    // ========================================================
    // TEST 7: WRONG RESPONSE TYPE
    // ========================================================

    #[test]
    fn rejects_unexpected_response_type() {
        let transfer_id = Uuid::new_v4();

        let frame = Frame::transfer_control(FrameKind::Accept, transfer_id).unwrap();

        assert!(matches!(
            expect_control_frame(&frame, FrameKind::TransferAck, transfer_id,),
            Err(TransferError::UnexpectedFrame(_))
        ));
    }
}
