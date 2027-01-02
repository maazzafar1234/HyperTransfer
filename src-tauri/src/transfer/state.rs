//! Background transfer workers and shared transfer lifecycle.

use std::io;

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};

use std::panic::{catch_unwind, AssertUnwindSafe};

use std::sync::{Arc, Mutex, MutexGuard};

use std::thread;

use std::time::Instant;

use serde::Serialize;
use uuid::Uuid;

use crate::discovery::{
    mdns::MdnsAdvertisement,
    network::{
        get_local_interfaces, validate_local_bind_address, validate_peer_endpoint, LocalInterface,
    },
    peer::LocalDevice,
    DiscoveryError,
};

use crate::files::SelectedSource;

use crate::security::identity::DeviceFingerprint;

use crate::security::paths::DestinationDirectory;

use super::{
    TransferError, TransferResult, TRANSFER_LISTENER_POLL_INTERVAL, TRANSFER_LISTEN_TIMEOUT,
};

use super::progress::{TransferDirection, TransferPhase, TransferProgress, TransferSnapshot};

use super::source::PreparedTransfer;

use super::{receiver, sender};

// ============================================================
// FRONTEND TRANSFER STATUS
// ============================================================

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferStatus {
    pub job_id: Option<Uuid>,

    pub running: bool,

    pub listener_endpoint: Option<SocketAddrV4>,

    pub peer_endpoint: Option<SocketAddrV4>,

    pub advertising: bool,

    pub warning: Option<String>,

    pub progress: Option<TransferSnapshot>,
}

// ============================================================
// ACTIVE TRANSFER JOB
// ============================================================

struct TransferJob {
    id: Uuid,

    running: bool,

    listener_endpoint: Option<SocketAddrV4>,

    peer_endpoint: Option<SocketAddrV4>,

    advertising: bool,

    warning: Option<String>,

    progress: Arc<TransferProgress>,
}

// ============================================================
// INTERNAL TRANSFER STATE
// ============================================================

#[derive(Default)]
struct StateInner {
    current: Option<TransferJob>,
}

// ============================================================
// SHARED TRANSFER STATE
// ============================================================

#[derive(Default)]
pub struct TransferState {
    inner: Arc<Mutex<StateInner>>,

    // Used by Tauri commands to serialize the initiation
    // of transfer operations and legacy device pairing.
    operation_gate: Mutex<()>,
}

// ============================================================
// TRANSFER STATE IMPLEMENTATION
// ============================================================

impl TransferState {
    // ========================================================
    // SHARED NETWORK OPERATION GUARD
    // ========================================================

    pub(crate) fn operation_guard(&self) -> TransferResult<MutexGuard<'_, ()>> {
        self.operation_gate
            .lock()
            .map_err(|_| TransferError::StateUnavailable)
    }

    // ========================================================
    // RETRIEVE CURRENT STATUS
    // ========================================================

    pub fn status(&self) -> TransferResult<TransferStatus> {
        let state = self
            .inner
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        snapshot_locked(&state)
    }

    // ========================================================
    // CHECK RUNNING TRANSFER
    // ========================================================

    pub fn is_running(&self) -> TransferResult<bool> {
        let state = self
            .inner
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        Ok(state.current.as_ref().is_some_and(|job| job.running))
    }

    // ========================================================
    // START SENDING FILES
    // ========================================================

    pub(crate) fn start_sender(
        &self,
        device: Arc<LocalDevice>,
        endpoint: SocketAddrV4,
        expected_peer: DeviceFingerprint,
        sources: Vec<SelectedSource>,
    ) -> TransferResult<TransferStatus> {
        // ====================================================
        // VALIDATE RECIPIENT IDENTITY
        // ====================================================

        if expected_peer == device.fingerprint() {
            return Err(TransferError::InvalidState(
                "Cannot send files to the local identity",
            ));
        }

        let interfaces = get_local_interfaces()?;

        validate_peer_endpoint(endpoint, &interfaces)?;

        // Include source preparation in the sender's
        // end-to-end timing.
        let progress = Arc::new(TransferProgress::new(TransferDirection::Send));

        // ====================================================
        // PREPARE SELECTED SOURCE FILES
        // ====================================================

        let prepared = PreparedTransfer::new(sources)?;

        let state = self
            .inner
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        ensure_idle(&state)?;

        // ====================================================
        // CREATE SENDER JOB
        // ====================================================

        let job = TransferJob {
            id: Uuid::new_v4(),

            running: true,

            listener_endpoint: None,

            peer_endpoint: Some(endpoint),

            advertising: false,

            warning: None,

            progress,
        };

        // ====================================================
        // LAUNCH BACKGROUND SENDER WORKER
        // ====================================================

        launch_locked(
            &self.inner,
            state,
            job,
            "hypertransfer-sender",
            move |progress, _, _| {
                sender::send_transfer(
                    endpoint,
                    device.identity(),
                    expected_peer,
                    &prepared,
                    progress,
                )
            },
        )
    }

    // ========================================================
    // START OFFLINE RECEIVER
    // ========================================================

    pub(crate) fn start_receiver(
        &self,
        device: Arc<LocalDevice>,
        bind_address: Ipv4Addr,
        expected_peer: DeviceFingerprint,
        destination: DestinationDirectory,
    ) -> TransferResult<TransferStatus> {
        // ====================================================
        // VALIDATE EXPECTED SENDER
        // ====================================================

        if expected_peer == device.fingerprint() {
            return Err(TransferError::InvalidState(
                "Cannot receive files from the local identity",
            ));
        }

        // ====================================================
        // VALIDATE LOCAL NETWORK INTERFACE
        // ====================================================

        let interfaces = get_local_interfaces()?;

        validate_local_bind_address(bind_address, &interfaces)?;

        let selected_interfaces: Vec<LocalInterface> = interfaces
            .iter()
            .filter(|interface| interface.address == bind_address)
            .cloned()
            .collect();

        let state = self
            .inner
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        ensure_idle(&state)?;

        // ====================================================
        // CREATE TCP LISTENER
        // ====================================================

        // Port zero allows the operating system to select
        // an available local TCP port.
        let listener = TcpListener::bind(SocketAddrV4::new(bind_address, 0))?;

        listener.set_nonblocking(true)?;

        let endpoint = match listener.local_addr()? {
            SocketAddr::V4(address) => address,

            SocketAddr::V6(_) => {
                return Err(DiscoveryError::InvalidAddress(
                    "Offline receiver currently supports IPv4",
                )
                .into());
            }
        };

        // ====================================================
        // PUBLISH mDNS ADVERTISEMENT
        // ====================================================

        let (advertisement, warning) =
            match MdnsAdvertisement::start(device.as_ref(), endpoint, &selected_interfaces) {
                Ok(advertisement) => (Some(advertisement), None),

                Err(error) => (
                    None,
                    Some(format!(
                        "Automatic discovery unavailable. \
                             Use the receiver IP address and port: {}",
                        error,
                    )),
                ),
            };

        // Advertisement failure does not prevent
        // manually connecting to the TCP receiver.
        let advertising = advertisement.is_some();

        // ====================================================
        // CREATE RECEIVER PROGRESS
        // ====================================================

        let progress = Arc::new(TransferProgress::new(TransferDirection::Receive));

        let job = TransferJob {
            id: Uuid::new_v4(),

            running: true,

            listener_endpoint: Some(endpoint),

            peer_endpoint: None,

            advertising,

            warning,

            progress,
        };

        // ====================================================
        // LAUNCH BACKGROUND RECEIVER WORKER
        // ====================================================

        launch_locked(
            &self.inner,
            state,
            job,
            "hypertransfer-receiver",
            move |progress, shared, job_id| {
                // Wait for one supported local connection.
                let accepted = wait_for_sender(&listener, &selected_interfaces, progress);

                // Stop discovery and listening, whether
                // acceptance succeeded or failed.
                drop(advertisement);

                drop(listener);

                clear_listener(shared, job_id)?;

                let stream = accepted?;

                let peer = stream.peer_addr()?;

                if let SocketAddr::V4(address) = peer {
                    set_peer_endpoint(shared, job_id, address)?;
                }

                // Authenticate the incoming device
                // and receive actual file contents.
                receiver::receive_transfer(
                    stream,
                    device.identity(),
                    expected_peer,
                    destination,
                    progress,
                )
            },
        )
    }

    // ========================================================
    // CANCEL ACTIVE TRANSFER
    // ========================================================

    pub fn cancel(&self, job_id: Uuid) -> TransferResult<TransferStatus> {
        let state = self
            .inner
            .lock()
            .map_err(|_| TransferError::StateUnavailable)?;

        let job = state.current.as_ref().ok_or(TransferError::NotRunning)?;

        if !job.running {
            return Err(TransferError::NotRunning);
        }

        // Prevent a stale frontend request from
        // cancelling a newly started transfer.
        if job.id != job_id {
            return Err(TransferError::InvalidState(
                "Transfer job identifier mismatch",
            ));
        }

        job.progress.request_cancel()?;

        // Cancellation is a request. The background
        // worker performs network and file cleanup.
        snapshot_locked(&state)
    }
}

// ============================================================
// VERIFY NO CONFLICTING TRANSFER
// ============================================================

fn ensure_idle(state: &StateInner) -> TransferResult<()> {
    if state.current.as_ref().is_some_and(|job| job.running) {
        return Err(TransferError::Busy);
    }

    Ok(())
}

// ============================================================
// GENERATE FRONTEND STATUS
// ============================================================

fn snapshot_locked(state: &StateInner) -> TransferResult<TransferStatus> {
    let Some(job) = state.current.as_ref() else {
        return Ok(TransferStatus::default());
    };

    Ok(TransferStatus {
        job_id: Some(job.id),

        running: job.running,

        listener_endpoint: job.listener_endpoint,

        peer_endpoint: job.peer_endpoint,

        advertising: job.advertising,

        warning: job.warning.clone(),

        progress: Some(job.progress.snapshot()?),
    })
}

// ============================================================
// BACKGROUND WORKER LAUNCHER
// ============================================================

fn launch_locked<F>(
    shared: &Arc<Mutex<StateInner>>,
    mut state: MutexGuard<'_, StateInner>,
    job: TransferJob,
    thread_name: &'static str,
    worker: F,
) -> TransferResult<TransferStatus>
where
    F: FnOnce(&TransferProgress, &Arc<Mutex<StateInner>>, Uuid) -> TransferResult<()>
        + Send
        + 'static,
{
    ensure_idle(&state)?;

    let job_id = job.id;

    let progress = Arc::clone(&job.progress);

    let worker_progress = Arc::clone(&progress);

    let worker_state = Arc::clone(shared);

    // Reserve the active job before starting its worker.
    state.current = Some(job);

    let spawned = thread::Builder::new()
        .name(thread_name.to_string())
        .spawn(move || {
            // Ensure an unexpected worker panic does not
            // permanently leave the application busy.
            let result = catch_unwind(AssertUnwindSafe(|| {
                worker(worker_progress.as_ref(), &worker_state, job_id)
            }))
            .unwrap_or_else(|_| {
                Err(TransferError::InvalidState(
                    "Transfer worker stopped unexpectedly",
                ))
            });

            finish_worker(&worker_state, job_id, worker_progress.as_ref(), result);
        });

    // ========================================================
    // HANDLE THREAD STARTUP FAILURE
    // ========================================================

    if let Err(error) = spawned {
        let error = TransferError::Io(error);

        let _ = progress.mark_failed(&error);

        if let Some(current) = state.current.as_mut() {
            current.running = false;

            current.listener_endpoint = None;

            current.advertising = false;
        }

        return Err(error);
    }

    snapshot_locked(&state)
}

// ============================================================
// WAIT FOR AN INCOMING SENDER
// ============================================================

fn wait_for_sender(
    listener: &TcpListener,
    interfaces: &[LocalInterface],
    progress: &TransferProgress,
) -> TransferResult<TcpStream> {
    let deadline = Instant::now() + TRANSFER_LISTEN_TIMEOUT;

    loop {
        progress.check_cancelled()?;

        if Instant::now() >= deadline {
            return Err(TransferError::Timeout);
        }

        match listener.accept() {
            Ok((stream, remote)) => {
                let SocketAddr::V4(endpoint) = remote else {
                    continue;
                };

                // Reject connections outside the
                // selected local network.
                if validate_peer_endpoint(endpoint, interfaces).is_err() {
                    continue;
                }

                progress.check_cancelled()?;

                return Ok(stream);
            }

            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(TRANSFER_LISTENER_POLL_INTERVAL);
            }

            Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                continue;
            }

            Err(error) => {
                return Err(error.into());
            }
        }
    }
}

// ============================================================
// CLEAR RECEIVER ADVERTISEMENT STATUS
// ============================================================

fn clear_listener(shared: &Arc<Mutex<StateInner>>, job_id: Uuid) -> TransferResult<()> {
    let mut state = shared.lock().map_err(|_| TransferError::StateUnavailable)?;

    let current = state.current.as_mut().ok_or(TransferError::NotRunning)?;

    if current.id != job_id {
        return Err(TransferError::InvalidState(
            "Listener job identifier mismatch",
        ));
    }

    current.listener_endpoint = None;

    current.advertising = false;

    Ok(())
}

// ============================================================
// UPDATE REMOTE PEER ENDPOINT
// ============================================================

fn set_peer_endpoint(
    shared: &Arc<Mutex<StateInner>>,
    job_id: Uuid,
    endpoint: SocketAddrV4,
) -> TransferResult<()> {
    let mut state = shared.lock().map_err(|_| TransferError::StateUnavailable)?;

    let current = state.current.as_mut().ok_or(TransferError::NotRunning)?;

    if current.id != job_id {
        return Err(TransferError::InvalidState("Peer job identifier mismatch"));
    }

    current.peer_endpoint = Some(endpoint);

    Ok(())
}

// ============================================================
// FINALIZE BACKGROUND TRANSFER WORKER
// ============================================================

fn finish_worker(
    shared: &Arc<Mutex<StateInner>>,
    job_id: Uuid,
    progress: &TransferProgress,
    result: TransferResult<()>,
) {
    match result {
        Ok(()) => {
            // A successful worker must have received
            // the required final acknowledgement.
            let completed = progress
                .snapshot()
                .map(|snapshot| snapshot.phase == TransferPhase::Completed)
                .unwrap_or(false);

            if !completed {
                let _ = progress.mark_failed(&TransferError::InvalidState(
                    "Transfer worker exited before completion",
                ));
            }
        }

        Err(error) => {
            let _ = progress.mark_failed(&error);
        }
    }

    // Workers release their transfer slot only after
    // the operation and its resource cleanup finish.
    if let Ok(mut state) = shared.lock() {
        if let Some(current) = state.current.as_mut() {
            if current.id == job_id {
                current.running = false;

                current.listener_endpoint = None;

                current.advertising = false;
            }
        }
    }
}

// ============================================================
// APPLICATION SHUTDOWN CLEANUP
// ============================================================

impl Drop for TransferState {
    fn drop(&mut self) {
        if let Ok(state) = self.inner.lock() {
            if let Some(current) = state.current.as_ref() {
                if current.running {
                    let _ = current.progress.request_cancel();
                }
            }
        }
    }
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    use std::sync::mpsc;

    use std::time::Duration;

    fn test_job() -> TransferJob {
        TransferJob {
            id: Uuid::new_v4(),

            running: true,

            listener_endpoint: None,

            peer_endpoint: None,

            advertising: false,

            warning: None,

            progress: Arc::new(TransferProgress::new(TransferDirection::Send)),
        }
    }

    fn wait_until_idle(state: &TransferState) {
        let deadline = Instant::now() + Duration::from_secs(3);

        while state.is_running().unwrap() {
            assert!(Instant::now() < deadline, "Transfer worker did not stop",);

            thread::sleep(Duration::from_millis(10));
        }
    }

    // ========================================================
    // TEST 1: INITIAL STATE
    // ========================================================

    #[test]
    fn initial_transfer_state_is_idle() {
        let state = TransferState::default();

        let status = state.status().unwrap();

        assert!(!status.running);

        assert!(status.job_id.is_none());

        assert!(status.progress.is_none());
    }

    // ========================================================
    // TEST 2: PREVENT CONCURRENT TRANSFERS
    // ========================================================

    #[test]
    fn rejects_conflicting_transfer_jobs() {
        let state = StateInner {
            current: Some(test_job()),
        };

        assert!(matches!(ensure_idle(&state), Err(TransferError::Busy)));
    }

    // ========================================================
    // TEST 3: BACKGROUND WORKER CANCELLATION
    // ========================================================

    #[test]
    fn background_transfer_can_be_cancelled() {
        let state = TransferState::default();

        let job = test_job();

        let job_id = job.id;

        let (release, waiting) = mpsc::channel::<()>();

        let lock = state.inner.lock().unwrap();

        launch_locked(
            &state.inner,
            lock,
            job,
            "transfer-cancel-test",
            move |progress, _, _| {
                waiting
                    .recv_timeout(Duration::from_secs(2))
                    .map_err(|_| TransferError::Timeout)?;

                progress.check_cancelled()
            },
        )
        .unwrap();

        assert!(state.is_running().unwrap());

        let status = state.cancel(job_id).unwrap();

        assert!(status.progress.unwrap().cancel_requested);

        release.send(()).unwrap();

        wait_until_idle(&state);

        let status = state.status().unwrap();

        assert!(!status.running);

        assert_eq!(status.progress.unwrap().phase, TransferPhase::Cancelled);
    }

    // ========================================================
    // TEST 4: REJECT STALE CANCELLATION REQUEST
    // ========================================================

    #[test]
    fn incorrect_job_id_cannot_cancel_transfer() {
        let state = TransferState::default();

        {
            let mut inner = state.inner.lock().unwrap();

            inner.current = Some(test_job());
        }

        assert!(matches!(
            state.cancel(Uuid::new_v4()),
            Err(TransferError::InvalidState(_))
        ));

        assert!(!state.status().unwrap().progress.unwrap().cancel_requested);
    }

    // ========================================================
    // TEST 5: RECEIVER WAIT CANCELLATION
    // ========================================================

    #[test]
    fn cancelled_receiver_stops_waiting() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();

        listener.set_nonblocking(true).unwrap();

        let progress = TransferProgress::new(TransferDirection::Receive);

        progress.request_cancel().unwrap();

        assert!(matches!(
            wait_for_sender(&listener, &[], &progress,),
            Err(TransferError::Cancelled)
        ));
    }

    // ========================================================
    // TEST 6: UNEXPECTED WORKER FAILURE
    // ========================================================

    #[test]
    fn unexpected_worker_exit_releases_transfer_slot() {
        let state = TransferState::default();

        let lock = state.inner.lock().unwrap();

        launch_locked(
            &state.inner,
            lock,
            test_job(),
            "transfer-failure-test",
            |_, _, _| Err(TransferError::InvalidState("Test worker failure")),
        )
        .unwrap();

        wait_until_idle(&state);

        let status = state.status().unwrap();

        assert!(!status.running);

        assert_eq!(status.progress.unwrap().phase, TransferPhase::Failed);
    }
}
