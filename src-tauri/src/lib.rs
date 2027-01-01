use std::sync::Arc;

use tauri::{DragDropEvent, Manager, WebviewEvent, WindowEvent};

// ============================================================
// HYPERTRANSFER MODULES
// ============================================================

mod commands;
mod discovery;
mod files;
mod optimization;
mod protocol;
mod security;
mod storage;
mod transfer;

use discovery::{pairing::PairingState, peer::LocalDevice};

// ============================================================
// APPLICATION ENTRY POINT
// ============================================================

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // ====================================================
        // TAURI PLUGINS
        // ====================================================
        .plugin(tauri_plugin_dialog::init())
        // ====================================================
        // SHARED APPLICATION STATE
        // ====================================================
        .manage(files::SelectionState::default())
        .manage(Arc::new(PairingState::default()))
        // ====================================================
        // APPLICATION INITIALIZATION
        // ====================================================
        .setup(|app| {
            let local_device = LocalDevice::generate_default()
                .map_err(|error| std::io::Error::other(error.to_string()))?;

            app.manage(Arc::new(local_device));

            Ok(())
        })
        // ====================================================
        // TAURI COMMAND REGISTRATION
        // ====================================================
        .invoke_handler(tauri::generate_handler![
            // Application information
            commands::app_info,
            // Native file selection
            commands::pick_native_files,
            commands::get_native_selection,
            commands::clear_native_selection,
            // Local device identity
            commands::get_local_device,
            // Local network discovery
            commands::get_local_interfaces,
            commands::scan_nearby_devices,
            // Offline receiver
            commands::start_offline_receiver,
            commands::get_offline_receiver_status,
            commands::cancel_offline_receiver,
            // Secure device pairing
            commands::pair_offline_device,
        ])
        // ====================================================
        // NATIVE WINDOW DRAG AND DROP
        // ====================================================
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }

            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                commands::handle_native_drop(window.app_handle().clone(), paths.clone());
            }
        })
        // ====================================================
        // WEBVIEW DRAG AND DROP
        // ====================================================
        .on_webview_event(|webview, event| {
            if webview.label() != "main" {
                return;
            }

            if let WebviewEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                commands::handle_native_drop(webview.app_handle().clone(), paths.clone());
            }
        })
        // ====================================================
        // START HYPERTRANSFER
        // ====================================================
        .run(tauri::generate_context!())
        .expect("HyperTransfer could not start");
}
