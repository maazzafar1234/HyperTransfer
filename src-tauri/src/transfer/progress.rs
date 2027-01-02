//! Thread-safe transfer progress, measured throughput,
//! end-to-end timing and cancellation.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

use std::time::Instant;

use serde::Serialize;
use uuid::Uuid;

use crate::protocol::manifest::{FileEntry, TransferManifest};

use super::{TransferError, TransferResult, TRANSFER_TARGET_SECONDS};

// ============================================================
// TRANSFER DIRECTION
// ============================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferDirection {
    Send,
    Receive,
}

// ============================================================
// TRANSFER PHASE
// ============================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferPhase {
    Waiting,
    Connecting,
    Authenticating,
    Negotiating,
    Transferring,
    Verifying,
    Completed,
    Cancelled,
    Failed,
}

impl TransferPhase {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
    }
}

// ============================================================
// FRONTEND PROGRESS SNAPSHOT
// ============================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferSnapshot {
    pub direction: TransferDirection,

    pub phase: TransferPhase,

    pub transfer_id: Option<Uuid>,

    // Decimal strings preserve exact u64 byte values
    // when passed to JavaScript.
    pub total_bytes: String,

    pub transferred_bytes: String,

    pub current_file: Option<String>,

    pub current_file_bytes: String,

    pub current_file_total: String,

    pub total_files: usize,

    pub completed_files: usize,

    pub percentage: f64,

    pub bytes_per_second: f64,

    pub mb_per_second: f64,

    pub mbps: f64,

    pub elapsed_seconds: f64,

    pub eta_seconds: Option<u64>,

    pub target_seconds: u64,

    pub estimated_within_target: Option<bool>,

    pub target_exceeded: bool,

    pub target_met: Option<bool>,

    pub cancel_requested: bool,

    pub error: Option<String>,
}

// ============================================================
// CURRENT FILE STATE
// ============================================================

struct ActiveFile {
    name: String,

    expected_bytes: u64,

    transferred_bytes: u64,
}

// ============================================================
// INTERNAL PROGRESS STATE
// ============================================================

struct ProgressState {
    direction: TransferDirection,

    phase: TransferPhase,

    transfer_id: Option<Uuid>,

    total_bytes: u64,

    transferred_bytes: u64,

    total_files: usize,

    completed_files: usize,

    active_file: Option<ActiveFile>,

    started_at: Option<Instant>,

    streaming_started_at: Option<Instant>,

    finished_at: Option<Instant>,

    error: Option<String>,
}

// ============================================================
// SHARED TRANSFER PROGRESS
// ============================================================

pub struct TransferProgress {
    state: Mutex<ProgressState>,

    cancellation: AtomicBool,
}

// ============================================================
// PROGRESS INITIALIZATION
// ============================================================

impl TransferProgress {
    pub fn new(direction: TransferDirection) -> Self {
        let (phase, started_at) = match direction {
            TransferDirection::Send => (TransferPhase::Connecting, Some(Instant::now())),

            TransferDirection::Receive => (TransferPhase::Waiting, None),
        };

        Self {
            state: Mutex::new(ProgressState {
                direction,
                phase,
                transfer_id: None,
                total_bytes: 0,
                transferred_bytes: 0,
                total_files: 0,
                completed_files: 0,
                active_file: None,
                started_at,
                streaming_started_at: None,
                finished_at: None,
                error: None,
            }),

            cancellation: AtomicBool::new(false),
        }
    }

    // ========================================================
    // PHASE MANAGEMENT
    // ========================================================

    pub fn set_phase(&self, phase: TransferPhase) -> TransferResult<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        self.check_cancelled()?;

        if state.phase.is_terminal() || phase.is_terminal() {
            return Err(TransferError::InvalidState(
                "Invalid terminal phase transition",
            ));
        }

        let allowed = state.phase == phase
            || matches!(
                (state.phase, phase),
                (TransferPhase::Waiting, TransferPhase::Connecting)
                    | (TransferPhase::Waiting, TransferPhase::Authenticating)
                    | (TransferPhase::Connecting, TransferPhase::Authenticating)
                    | (TransferPhase::Authenticating, TransferPhase::Negotiating)
                    | (TransferPhase::Negotiating, TransferPhase::Transferring)
                    | (TransferPhase::Transferring, TransferPhase::Verifying)
            );

        if !allowed {
            return Err(TransferError::InvalidState(
                "Invalid transfer phase transition",
            ));
        }

        if phase == TransferPhase::Transferring && state.transfer_id.is_none() {
            return Err(TransferError::InvalidState(
                "Transfer manifest is not initialized",
            ));
        }

        if phase == TransferPhase::Verifying
            && (state.transferred_bytes != state.total_bytes
                || state.completed_files != state.total_files
                || state.active_file.is_some())
        {
            return Err(TransferError::InvalidState(
                "File streaming is not complete",
            ));
        }

        // Receiver waiting time is excluded from the actual
        // end-to-end transfer timing measurement.
        if phase != TransferPhase::Waiting && state.started_at.is_none() {
            state.started_at = Some(Instant::now());
        }

        if phase == TransferPhase::Transferring && state.streaming_started_at.is_none() {
            state.streaming_started_at = Some(Instant::now());
        }

        state.phase = phase;

        Ok(())
    }

    // ========================================================
    // INITIALIZE TRANSFER MANIFEST
    // ========================================================

    pub fn set_manifest(&self, manifest: &TransferManifest) -> TransferResult<()> {
        manifest.validate()?;

        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        self.check_cancelled()?;

        if state.phase != TransferPhase::Negotiating {
            return Err(TransferError::InvalidState(
                "Manifest requires the negotiating phase",
            ));
        }

        if state.transfer_id.is_some() {
            return Err(TransferError::InvalidState(
                "Manifest is already initialized",
            ));
        }

        state.transfer_id = Some(manifest.transfer_id);

        state.total_bytes = manifest.total_bytes;

        state.total_files = manifest.file_count();

        Ok(())
    }

    // ========================================================
    // START INDIVIDUAL FILE
    // ========================================================

    pub fn begin_file(&self, file: &FileEntry) -> TransferResult<()> {
        file.validate()?;

        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        self.check_cancelled()?;

        if state.phase != TransferPhase::Transferring
            || state.active_file.is_some()
            || state.completed_files >= state.total_files
        {
            return Err(TransferError::InvalidState("Cannot start another file"));
        }

        let remaining = state
            .total_bytes
            .checked_sub(state.transferred_bytes)
            .ok_or(TransferError::ByteCountOverflow)?;

        if file.size_bytes > remaining {
            return Err(TransferError::InvalidState(
                "File exceeds remaining transfer size",
            ));
        }

        state.active_file = Some(ActiveFile {
            name: file.name.clone(),

            expected_bytes: file.size_bytes,

            transferred_bytes: 0,
        });

        Ok(())
    }

    // ========================================================
    // UPDATE TRANSFERRED BYTES
    // ========================================================

    pub fn advance(&self, bytes: u64) -> TransferResult<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        self.check_cancelled()?;

        if state.phase != TransferPhase::Transferring {
            return Err(TransferError::InvalidState("Transfer is not streaming"));
        }

        let total = state
            .transferred_bytes
            .checked_add(bytes)
            .ok_or(TransferError::ByteCountOverflow)?;

        if total > state.total_bytes {
            return Err(TransferError::InvalidState(
                "Transferred bytes exceed manifest size",
            ));
        }

        let file = state
            .active_file
            .as_mut()
            .ok_or(TransferError::InvalidState("No active file"))?;

        let file_total = file
            .transferred_bytes
            .checked_add(bytes)
            .ok_or(TransferError::ByteCountOverflow)?;

        if file_total > file.expected_bytes {
            return Err(TransferError::InvalidState(
                "Transferred bytes exceed file size",
            ));
        }

        file.transferred_bytes = file_total;

        state.transferred_bytes = total;

        Ok(())
    }

    // ========================================================
    // COMPLETE INDIVIDUAL FILE
    // ========================================================

    pub fn complete_file(&self) -> TransferResult<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        self.check_cancelled()?;

        if state.phase != TransferPhase::Transferring {
            return Err(TransferError::InvalidState("Transfer is not streaming"));
        }

        let file = state
            .active_file
            .as_ref()
            .ok_or(TransferError::InvalidState("No active file"))?;

        if file.transferred_bytes != file.expected_bytes {
            return Err(TransferError::InvalidState("File streaming is incomplete"));
        }

        if state.completed_files >= state.total_files {
            return Err(TransferError::InvalidState("File count exceeds manifest"));
        }

        state.completed_files += 1;

        state.active_file = None;

        Ok(())
    }

    // ========================================================
    // COMPLETE ENTIRE TRANSFER
    // ========================================================

    pub fn mark_completed(&self) -> TransferResult<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        self.check_cancelled()?;

        if state.phase != TransferPhase::Verifying
            || state.transfer_id.is_none()
            || state.transferred_bytes != state.total_bytes
            || state.completed_files != state.total_files
            || state.active_file.is_some()
        {
            return Err(TransferError::InvalidState(
                "Transfer cannot be marked complete",
            ));
        }

        state.phase = TransferPhase::Completed;

        state.finished_at = Some(Instant::now());

        Ok(())
    }

    // ========================================================
    // FAILED OR CANCELLED TRANSFER
    // ========================================================

    pub fn mark_failed(&self, error: &TransferError) -> TransferResult<()> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        if state.phase.is_terminal() {
            return Ok(());
        }

        if self.is_cancelled() || matches!(error, TransferError::Cancelled) {
            state.phase = TransferPhase::Cancelled;

            state.error = Some("Transfer cancelled".to_string());
        } else {
            state.phase = TransferPhase::Failed;

            state.error = Some(error.to_string());
        }

        state.finished_at = Some(Instant::now());

        Ok(())
    }

    // ========================================================
    // CANCELLATION
    // ========================================================

    pub fn request_cancel(&self) -> TransferResult<()> {
        let state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        if state.phase.is_terminal() {
            return Err(TransferError::NotRunning);
        }

        self.cancellation.store(true, Ordering::Release);

        Ok(())
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.load(Ordering::Acquire)
    }

    pub fn check_cancelled(&self) -> TransferResult<()> {
        if self.is_cancelled() {
            return Err(TransferError::Cancelled);
        }

        Ok(())
    }

    pub fn cancellation_flag(&self) -> &AtomicBool {
        &self.cancellation
    }

    // ========================================================
    // GENERATE PROGRESS SNAPSHOT
    // ========================================================

    pub fn snapshot(&self) -> TransferResult<TransferSnapshot> {
        let state = self
            .state
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        let now = state.finished_at.unwrap_or_else(Instant::now);

        // Actual elapsed end-to-end time.
        let elapsed_seconds = state
            .started_at
            .map(|started| now.saturating_duration_since(started).as_secs_f64())
            .unwrap_or(0.0);

        // Average payload streaming speed.
        let streaming_seconds = state
            .streaming_started_at
            .map(|started| now.saturating_duration_since(started).as_secs_f64())
            .unwrap_or(0.0);

        let bytes_per_second = if streaming_seconds > 0.0 {
            state.transferred_bytes as f64 / streaming_seconds
        } else {
            0.0
        };

        // Decimal units.
        let mb_per_second = bytes_per_second / 1_000_000.0;

        let mbps = bytes_per_second * 8.0 / 1_000_000.0;

        // Completion percentage.
        let percentage = if state.phase == TransferPhase::Completed {
            100.0
        } else if state.total_bytes > 0 {
            (state.transferred_bytes as f64 / state.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };

        let remaining = state.total_bytes.saturating_sub(state.transferred_bytes);

        // ETA is an estimate based on measured average speed.
        let eta_seconds = if state.phase == TransferPhase::Completed {
            Some(0)
        } else if state.phase == TransferPhase::Transferring
            && remaining > 0
            && bytes_per_second > 0.0
        {
            Some((remaining as f64 / bytes_per_second).ceil() as u64)
        } else {
            None
        };

        let target_exceeded = elapsed_seconds > TRANSFER_TARGET_SECONDS as f64;

        let estimated_within_target =
            eta_seconds.map(|eta| elapsed_seconds + eta as f64 <= TRANSFER_TARGET_SECONDS as f64);

        // Only a successfully completed transfer receives
        // a definitive target result.
        let target_met = if state.phase == TransferPhase::Completed {
            Some(!target_exceeded)
        } else {
            None
        };

        let current_file = state.active_file.as_ref().map(|file| file.name.clone());

        let current_file_bytes = state
            .active_file
            .as_ref()
            .map(|file| file.transferred_bytes)
            .unwrap_or(0)
            .to_string();

        let current_file_total = state
            .active_file
            .as_ref()
            .map(|file| file.expected_bytes)
            .unwrap_or(0)
            .to_string();

        Ok(TransferSnapshot {
            direction: state.direction,

            phase: state.phase,

            transfer_id: state.transfer_id,

            total_bytes: state.total_bytes.to_string(),

            transferred_bytes: state.transferred_bytes.to_string(),

            current_file,

            current_file_bytes,

            current_file_total,

            total_files: state.total_files,

            completed_files: state.completed_files,

            percentage,

            bytes_per_second,

            mb_per_second,

            mbps,

            elapsed_seconds,

            eta_seconds,

            target_seconds: TRANSFER_TARGET_SECONDS,

            estimated_within_target,

            target_exceeded,

            target_met,

            cancel_requested: self.is_cancelled(),

            error: state.error.clone(),
        })
    }
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare_progress(size: u64) -> (TransferProgress, FileEntry) {
        let file = FileEntry::new("dataset.bin", size).unwrap();

        let manifest = TransferManifest::new(vec![file.clone()]).unwrap();

        let progress = TransferProgress::new(TransferDirection::Send);

        progress.set_phase(TransferPhase::Authenticating).unwrap();

        progress.set_phase(TransferPhase::Negotiating).unwrap();

        progress.set_manifest(&manifest).unwrap();

        progress.set_phase(TransferPhase::Transferring).unwrap();

        progress.begin_file(&file).unwrap();

        (progress, file)
    }

    #[test]
    fn progress_reports_transferred_bytes() {
        let (progress, _) = prepare_progress(1000);

        progress.advance(400).unwrap();

        let snapshot = progress.snapshot().unwrap();

        assert_eq!(snapshot.transferred_bytes, "400");

        assert_eq!(snapshot.total_bytes, "1000");

        assert_eq!(snapshot.percentage, 40.0);
    }

    #[test]
    fn progress_preserves_large_byte_counts() {
        let size = 9_007_199_254_740_993u64;

        let (progress, _) = prepare_progress(size);

        progress.advance(size).unwrap();

        let snapshot = progress.snapshot().unwrap();

        assert_eq!(snapshot.transferred_bytes, size.to_string());
    }

    #[test]
    fn progress_rejects_excess_bytes() {
        let (progress, _) = prepare_progress(100);

        assert!(progress.advance(101).is_err());

        assert_eq!(progress.snapshot().unwrap().transferred_bytes, "0");
    }

    #[test]
    fn incomplete_file_cannot_be_completed() {
        let (progress, _) = prepare_progress(100);

        progress.advance(50).unwrap();

        assert!(progress.complete_file().is_err());
    }

    #[test]
    fn completed_transfer_requires_verification_phase() {
        let (progress, _) = prepare_progress(100);

        progress.advance(100).unwrap();

        progress.complete_file().unwrap();

        assert!(progress.mark_completed().is_err());

        progress.set_phase(TransferPhase::Verifying).unwrap();

        progress.mark_completed().unwrap();

        let snapshot = progress.snapshot().unwrap();

        assert_eq!(snapshot.phase, TransferPhase::Completed);

        assert_eq!(snapshot.percentage, 100.0);

        assert_eq!(snapshot.completed_files, 1);

        assert_eq!(snapshot.target_met, Some(true));
    }

    #[test]
    fn zero_length_files_are_supported() {
        let (progress, _) = prepare_progress(0);

        progress.complete_file().unwrap();

        progress.set_phase(TransferPhase::Verifying).unwrap();

        progress.mark_completed().unwrap();

        assert_eq!(progress.snapshot().unwrap().percentage, 100.0);
    }

    #[test]
    fn cancellation_prevents_further_progress() {
        let (progress, _) = prepare_progress(100);

        progress.request_cancel().unwrap();

        assert!(progress.is_cancelled());

        assert!(matches!(
            progress.advance(10),
            Err(TransferError::Cancelled)
        ));

        progress.mark_failed(&TransferError::Cancelled).unwrap();

        assert_eq!(progress.snapshot().unwrap().phase, TransferPhase::Cancelled);
    }

    #[test]
    fn receiver_waiting_time_is_excluded() {
        let progress = TransferProgress::new(TransferDirection::Receive);

        let snapshot = progress.snapshot().unwrap();

        assert_eq!(snapshot.phase, TransferPhase::Waiting);

        assert_eq!(snapshot.elapsed_seconds, 0.0);
    }

    #[test]
    fn invalid_phase_transitions_are_rejected() {
        let progress = TransferProgress::new(TransferDirection::Send);

        assert!(progress.set_phase(TransferPhase::Verifying).is_err());
    }
}
