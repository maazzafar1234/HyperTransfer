use crate::discovery::{
    mdns,
    network::{self, LocalInterface},
    pairing::{self, PairingPhase, PairingReceipt, PairingState, PairingStatus},
    peer::{LocalDevice, LocalDeviceInfo, PeerRecord},
};

use crate::files::{SelectionMetadata, SelectionState};

use crate::security::{identity::DeviceFingerprint, paths::DestinationDirectory};

use crate::transfer::state::{TransferState, TransferStatus};

use std::{
    net::Ipv4Addr,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use tauri::{AppHandle, Emitter, Manager, State};

use tauri_plugin_dialog::DialogExt;

use uuid::Uuid;

// ============================================================
// APPLICATION INFORMATION
// ============================================================

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: &'static str,

    version: &'static str,

    transfer_engine_ready: bool,

    offline_transfer_engine_ready: bool,

    online_transfer_engine_ready: bool,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "HyperTransfer",

        version: env!("CARGO_PKG_VERSION"),

        transfer_engine_ready: true,

        offline_transfer_engine_ready: true,

        online_transfer_engine_ready: false,
    }
}

// ============================================================
// NATIVE FILE SELECTION
// ============================================================

#[tauri::command]
pub async fn pick_native_files(app: AppHandle) -> Result<Option<SelectionMetadata>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .set_title("Choose files to send")
            .blocking_pick_files()
        else {
            return Ok(None);
        };

        if picked.is_empty() {
            return Ok(None);
        }

        let paths = picked
            .into_iter()
            .map(|file| file.into_path().map_err(|error| error.to_string()))
            .collect::<Result<Vec<PathBuf>, String>>()?;

        let selected = app.state::<SelectionState>().replace(paths);

        selected.map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn get_native_selection(
    state: State<'_, SelectionState>,
) -> Result<Option<SelectionMetadata>, String> {
    state.snapshot()
}

#[tauri::command]
pub fn clear_native_selection(state: State<'_, SelectionState>) -> Result<(), String> {
    state.clear()
}

// ============================================================
// NATIVE DRAG AND DROP
// ============================================================

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectionEvent {
    selection: Option<SelectionMetadata>,

    error: Option<String>,
}

pub fn handle_native_drop(app: AppHandle, paths: Vec<PathBuf>) {
    if !app.state::<SelectionState>().accept_drop(&paths) {
        return;
    }

    tauri::async_runtime::spawn_blocking(move || {
        let message = match app.state::<SelectionState>().replace(paths) {
            Ok(selection) => SelectionEvent {
                selection: Some(selection),
                error: None,
            },

            Err(error) => SelectionEvent {
                selection: None,
                error: Some(error),
            },
        };

        let _ = app.emit("native-file-selection", message);
    });
}

// ============================================================
// LOCAL DEVICE IDENTITY
// ============================================================

#[tauri::command]
pub fn get_local_device(state: State<'_, Arc<LocalDevice>>) -> LocalDeviceInfo {
    state.inner().info()
}

// ============================================================
// LOCAL NETWORK INTERFACES
// ============================================================

#[tauri::command]
pub fn get_local_interfaces() -> Result<Vec<LocalInterface>, String> {
    network::get_local_interfaces().map_err(|error| error.to_string())
}

// ============================================================
// NEARBY DEVICE DISCOVERY
// ============================================================

#[tauri::command]
pub async fn scan_nearby_devices(app: AppHandle) -> Result<Vec<PeerRecord>, String> {
    let device = Arc::clone(app.state::<Arc<LocalDevice>>().inner());

    tauri::async_runtime::spawn_blocking(move || {
        mdns::scan_nearby_devices(device.as_ref()).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// LEGACY PAIRING-ONLY RECEIVER
// ============================================================

#[tauri::command]
pub async fn start_offline_receiver(
    app: AppHandle,
    bind_address: String,
    expected_peer_fingerprint: String,
) -> Result<PairingStatus, String> {
    let address = parse_bind_address(&bind_address)?;

    let fingerprint = parse_expected_fingerprint(&expected_peer_fingerprint)?;

    let device = Arc::clone(app.state::<Arc<LocalDevice>>().inner());

    let pairing_state = Arc::clone(app.state::<Arc<PairingState>>().inner());

    let transfer_state = Arc::clone(app.state::<Arc<TransferState>>().inner());

    tauri::async_runtime::spawn_blocking(move || {
        // Prevent conflicting pairing and transfer jobs.
        let _guard = transfer_state
            .operation_guard()
            .map_err(|error| error.to_string())?;

        ensure_transfer_idle(transfer_state.as_ref())?;

        pairing_state
            .start_receiver(device, address, fingerprint)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// LEGACY RECEIVER STATUS
// ============================================================

#[tauri::command]
pub fn get_offline_receiver_status(
    state: State<'_, Arc<PairingState>>,
) -> Result<PairingStatus, String> {
    state.status().map_err(|error| error.to_string())
}

// ============================================================
// CANCEL LEGACY RECEIVER
// ============================================================

#[tauri::command]
pub fn cancel_offline_receiver(state: State<'_, Arc<PairingState>>) -> Result<(), String> {
    state.cancel_receiver().map_err(|error| error.to_string())
}

// ============================================================
// LEGACY OUTBOUND DEVICE PAIRING
// ============================================================

#[tauri::command]
pub async fn pair_offline_device(
    app: AppHandle,
    endpoint: String,
    expected_peer_fingerprint: String,
) -> Result<PairingReceipt, String> {
    let fingerprint = parse_expected_fingerprint(&expected_peer_fingerprint)?;

    let device = Arc::clone(app.state::<Arc<LocalDevice>>().inner());

    let pairing_state = Arc::clone(app.state::<Arc<PairingState>>().inner());

    let transfer_state = Arc::clone(app.state::<Arc<TransferState>>().inner());

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = transfer_state
            .operation_guard()
            .map_err(|error| error.to_string())?;

        ensure_transfer_idle(transfer_state.as_ref())?;

        ensure_pairing_idle(pairing_state.as_ref())?;

        let interfaces = network::get_local_interfaces().map_err(|error| error.to_string())?;

        let peer_endpoint = network::parse_manual_endpoint(&endpoint, &interfaces)
            .map_err(|error| error.to_string())?;

        pairing::pair_outbound(device.as_ref(), peer_endpoint, fingerprint)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// RECEIVE DESTINATION INFORMATION
// ============================================================

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiveDestinationInfo {
    pub display_path: String,
}

// ============================================================
// TRUSTED RECEIVE DESTINATION STATE
// ============================================================

#[derive(Default)]
pub struct ReceiveDestinationState {
    current: Mutex<Option<DestinationDirectory>>,
}

impl ReceiveDestinationState {
    // Store only a locally selected and validated directory.
    fn replace(&self, destination: DestinationDirectory) -> Result<ReceiveDestinationInfo, String> {
        let info = ReceiveDestinationInfo {
            display_path: destination.root().to_string_lossy().into_owned(),
        };

        *self
            .current
            .lock()
            .map_err(|_| "Destination state unavailable.".to_string())? = Some(destination);

        Ok(info)
    }

    // Retrieve display information for the frontend.
    fn snapshot(&self) -> Result<Option<ReceiveDestinationInfo>, String> {
        let current = self
            .current
            .lock()
            .map_err(|_| "Destination state unavailable.".to_string())?;

        Ok(current.as_ref().map(|destination| ReceiveDestinationInfo {
            display_path: destination.root().to_string_lossy().into_owned(),
        }))
    }

    // Rust-only destination snapshot.
    fn selected(&self) -> Result<DestinationDirectory, String> {
        let current = self
            .current
            .lock()
            .map_err(|_| "Destination state unavailable.".to_string())?;

        current
            .as_ref()
            .cloned()
            .ok_or_else(|| "Choose a destination folder before receiving files.".to_string())
    }

    fn clear(&self) -> Result<(), String> {
        *self
            .current
            .lock()
            .map_err(|_| "Destination state unavailable.".to_string())? = None;

        Ok(())
    }
}

// ============================================================
// PICK RECEIVE DESTINATION USING NATIVE DIALOG
// ============================================================

#[tauri::command]
pub async fn pick_receive_directory(
    app: AppHandle,
) -> Result<Option<ReceiveDestinationInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .set_title("Choose where to save received files")
            .blocking_pick_folder()
        else {
            return Ok(None);
        };

        let path = picked.into_path().map_err(|error| error.to_string())?;

        let destination = DestinationDirectory::new(path).map_err(|error| error.to_string())?;

        app.state::<ReceiveDestinationState>()
            .replace(destination)
            .map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// GET CHOSEN RECEIVE DESTINATION
// ============================================================

#[tauri::command]
pub fn get_receive_directory(
    state: State<'_, ReceiveDestinationState>,
) -> Result<Option<ReceiveDestinationInfo>, String> {
    state.snapshot()
}

// ============================================================
// CLEAR RECEIVE DESTINATION
// ============================================================

#[tauri::command]
pub fn clear_receive_directory(state: State<'_, ReceiveDestinationState>) -> Result<(), String> {
    state.clear()
}

// ============================================================
// START ACTUAL FILE TRANSFER
// ============================================================

#[tauri::command]
pub async fn start_file_sender(
    app: AppHandle,
    endpoint: String,
    expected_peer_fingerprint: String,
) -> Result<TransferStatus, String> {
    let fingerprint = parse_expected_fingerprint(&expected_peer_fingerprint)?;

    let device = Arc::clone(app.state::<Arc<LocalDevice>>().inner());

    let pairing_state = Arc::clone(app.state::<Arc<PairingState>>().inner());

    let transfer_state = Arc::clone(app.state::<Arc<TransferState>>().inner());

    tauri::async_runtime::spawn_blocking(move || {
        // Prevent conflicts with existing pairing operations.
        let _guard = transfer_state
            .operation_guard()
            .map_err(|error| error.to_string())?;

        ensure_transfer_idle(transfer_state.as_ref())?;

        ensure_pairing_idle(pairing_state.as_ref())?;

        // Retrieve file paths from trusted native state.
        //
        // The JavaScript command does not accept file paths.
        let sources = app.state::<SelectionState>().selected_sources()?;

        let interfaces = network::get_local_interfaces().map_err(|error| error.to_string())?;

        let peer_endpoint = network::parse_manual_endpoint(&endpoint, &interfaces)
            .map_err(|error| error.to_string())?;

        // Launch the background sender worker.
        transfer_state
            .start_sender(device, peer_endpoint, fingerprint, sources)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// START ACTUAL FILE RECEIVER
// ============================================================

#[tauri::command]
pub async fn start_file_receiver(
    app: AppHandle,
    bind_address: String,
    expected_peer_fingerprint: String,
) -> Result<TransferStatus, String> {
    let address = parse_bind_address(&bind_address)?;

    let fingerprint = parse_expected_fingerprint(&expected_peer_fingerprint)?;

    let device = Arc::clone(app.state::<Arc<LocalDevice>>().inner());

    let pairing_state = Arc::clone(app.state::<Arc<PairingState>>().inner());

    let transfer_state = Arc::clone(app.state::<Arc<TransferState>>().inner());

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = transfer_state
            .operation_guard()
            .map_err(|error| error.to_string())?;

        ensure_transfer_idle(transfer_state.as_ref())?;

        ensure_pairing_idle(pairing_state.as_ref())?;

        // Retrieve the user-approved destination directory
        // from trusted native state.
        let destination = app.state::<ReceiveDestinationState>().selected()?;

        // Launch the background receiver worker.
        transfer_state
            .start_receiver(device, address, fingerprint, destination)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// RETRIEVE LIVE TRANSFER PROGRESS
// ============================================================

#[tauri::command]
pub fn get_transfer_status(state: State<'_, Arc<TransferState>>) -> Result<TransferStatus, String> {
    state.status().map_err(|error| error.to_string())
}

// ============================================================
// CANCEL ACTUAL FILE TRANSFER
// ============================================================

#[tauri::command]
pub fn cancel_transfer(
    state: State<'_, Arc<TransferState>>,
    job_id: String,
) -> Result<TransferStatus, String> {
    let job_id = parse_job_id(&job_id)?;

    state.cancel(job_id).map_err(|error| error.to_string())
}

// ============================================================
// CONFLICTING OPERATION VALIDATION
// ============================================================

fn ensure_pairing_idle(pairing_state: &PairingState) -> Result<(), String> {
    let status = pairing_state.status().map_err(|error| error.to_string())?;

    if status.phase == PairingPhase::Listening {
        return Err("Stop the pairing-only receiver before starting a file transfer.".to_string());
    }

    Ok(())
}

fn ensure_transfer_idle(transfer_state: &TransferState) -> Result<(), String> {
    if transfer_state
        .is_running()
        .map_err(|error| error.to_string())?
    {
        return Err("Another file transfer is already running.".to_string());
    }

    Ok(())
}

// ============================================================
// INPUT VALIDATION
// ============================================================

fn parse_bind_address(input: &str) -> Result<Ipv4Addr, String> {
    input
        .trim()
        .parse::<Ipv4Addr>()
        .map_err(|_| "Enter a valid local IPv4 address.".to_string())
}

fn parse_expected_fingerprint(input: &str) -> Result<DeviceFingerprint, String> {
    input
        .trim()
        .parse::<DeviceFingerprint>()
        .map_err(|_| "Enter a valid 64-character hexadecimal device fingerprint.".to_string())
}

fn parse_job_id(input: &str) -> Result<Uuid, String> {
    let job_id = Uuid::parse_str(input.trim())
        .map_err(|_| "Invalid transfer job identifier.".to_string())?;

    if job_id.is_nil() {
        return Err("Transfer job identifier cannot be empty.".to_string());
    }

    Ok(job_id)
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {

    use super::*;

    // ========================================================
    // TEST 1: TRANSFER ENGINE INFORMATION
    // ========================================================

    #[test]
    fn reports_offline_transfer_engine_available() {
        let info = app_info();

        assert_eq!(info.name, "HyperTransfer");

        assert!(info.transfer_engine_ready);

        assert!(info.offline_transfer_engine_ready);

        assert!(!info.online_transfer_engine_ready);
    }

    // ========================================================
    // TEST 2: IPv4 ADDRESS VALIDATION
    // ========================================================

    #[test]
    fn validates_ipv4_bind_address() {
        assert_eq!(
            parse_bind_address("192.168.1.10",).unwrap(),
            Ipv4Addr::new(192, 168, 1, 10)
        );

        assert!(parse_bind_address("invalid-address",).is_err());

        assert!(parse_bind_address("::1").is_err());
    }

    // ========================================================
    // TEST 3: FINGERPRINT VALIDATION
    // ========================================================

    #[test]
    fn validates_expected_device_fingerprint() {
        let valid = "ab".repeat(32);

        assert!(parse_expected_fingerprint(&valid,).is_ok());

        assert!(parse_expected_fingerprint("1234",).is_err());

        assert!(parse_expected_fingerprint(&"zz".repeat(32),).is_err());
    }

    // ========================================================
    // TEST 4: TRANSFER JOB IDENTIFIER
    // ========================================================

    #[test]
    fn validates_transfer_job_identifier() {
        let job_id = Uuid::new_v4();

        assert_eq!(parse_job_id(&job_id.to_string(),).unwrap(), job_id);

        assert!(parse_job_id("invalid-id").is_err());

        assert!(parse_job_id(&Uuid::nil().to_string(),).is_err());
    }

    // ========================================================
    // TEST 5: RECEIVE DESTINATION STATE
    // ========================================================

    #[test]
    fn receive_destination_requires_local_selection() {
        let state = ReceiveDestinationState::default();

        assert!(state.selected().is_err());

        assert!(state.snapshot().unwrap().is_none());

        let directory =
            std::env::temp_dir().join(format!("hypertransfer-receive-{}", Uuid::new_v4(),));

        std::fs::create_dir(&directory).unwrap();

        let destination = DestinationDirectory::new(&directory).unwrap();

        state.replace(destination).unwrap();

        let selected = state.selected().unwrap();

        assert_eq!(
            selected.root(),
            std::fs::canonicalize(&directory,).unwrap().as_path()
        );

        state.clear().unwrap();

        assert!(state.selected().is_err());

        std::fs::remove_dir_all(directory).unwrap();
    }
}
