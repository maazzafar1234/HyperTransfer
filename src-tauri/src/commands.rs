use crate::discovery::{
    mdns,
    network::{self, LocalInterface},
    pairing::{self, PairingReceipt, PairingState, PairingStatus},
    peer::{LocalDevice, LocalDeviceInfo, PeerRecord},
};

use crate::files::{SelectionMetadata, SelectionState};
use crate::security::identity::DeviceFingerprint;

use std::{net::Ipv4Addr, path::PathBuf, sync::Arc};

use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

// ============================================================
// APPLICATION INFORMATION
// ============================================================

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
    transfer_engine_ready: bool,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "HyperTransfer",
        version: env!("CARGO_PKG_VERSION"),
        transfer_engine_ready: false,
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
// OFFLINE RECEIVER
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

    tauri::async_runtime::spawn_blocking(move || {
        pairing_state
            .start_receiver(device, address, fingerprint)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

// ============================================================
// RECEIVER STATUS
// ============================================================

#[tauri::command]
pub fn get_offline_receiver_status(
    state: State<'_, Arc<PairingState>>,
) -> Result<PairingStatus, String> {
    state.status().map_err(|error| error.to_string())
}

// ============================================================
// CANCEL OFFLINE RECEIVER
// ============================================================

#[tauri::command]
pub fn cancel_offline_receiver(state: State<'_, Arc<PairingState>>) -> Result<(), String> {
    state.cancel_receiver().map_err(|error| error.to_string())
}

// ============================================================
// OUTBOUND SECURE DEVICE PAIRING
// ============================================================

#[tauri::command]
pub async fn pair_offline_device(
    app: AppHandle,
    endpoint: String,
    expected_peer_fingerprint: String,
) -> Result<PairingReceipt, String> {
    let fingerprint = parse_expected_fingerprint(&expected_peer_fingerprint)?;

    let device = Arc::clone(app.state::<Arc<LocalDevice>>().inner());

    tauri::async_runtime::spawn_blocking(move || {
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

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foundation_reports_no_real_transfer_engine() {
        let info = app_info();

        assert_eq!(info.name, "HyperTransfer");
        assert!(!info.transfer_engine_ready);
    }

    #[test]
    fn validates_ipv4_bind_address() {
        assert_eq!(
            parse_bind_address("192.168.1.10").unwrap(),
            Ipv4Addr::new(192, 168, 1, 10)
        );

        assert!(parse_bind_address("invalid-address").is_err());

        assert!(parse_bind_address("::1").is_err());
    }

    #[test]
    fn validates_expected_device_fingerprint() {
        let valid = "ab".repeat(32);

        assert!(parse_expected_fingerprint(&valid).is_ok());

        assert!(parse_expected_fingerprint("1234").is_err());

        assert!(parse_expected_fingerprint(&"zz".repeat(32)).is_err());
    }
}
