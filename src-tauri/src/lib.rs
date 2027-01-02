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

// ============================================================
// APPLICATION STATE IMPORTS
// ============================================================

use commands::ReceiveDestinationState;

use discovery::{pairing::PairingState, peer::LocalDevice};

use transfer::state::TransferState;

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
        // MODULE 02: NATIVE FILE SELECTION STATE
        // ====================================================
        .manage(files::SelectionState::default())
        // ====================================================
        // MODULE 04: DEVICE PAIRING STATE
        // ====================================================
        .manage(Arc::new(PairingState::default()))
        // ====================================================
        // MODULE 05: RECEIVE DESTINATION STATE
        // ====================================================
        .manage(ReceiveDestinationState::default())
        // ====================================================
        // MODULE 05: REAL TRANSFER ENGINE STATE
        // ====================================================
        .manage(Arc::new(TransferState::default()))
        // ====================================================
        // APPLICATION INITIALIZATION
        // ====================================================
        .setup(|app| {
            // Generate local cryptographic device identity.
            let local_device = LocalDevice::generate_default()
                .map_err(|error| std::io::Error::other(error.to_string()))?;

            // Share the local identity with discovery,
            // pairing and transfer workers.
            app.manage(Arc::new(local_device));

            Ok(())
        })
        // ====================================================
        // TAURI COMMAND REGISTRATION
        // ====================================================
        .invoke_handler(tauri::generate_handler![
            // ============================================
            // APPLICATION INFORMATION
            // ============================================
            commands::app_info,
            // ============================================
            // MODULE 02: NATIVE FILE SELECTION
            // ============================================
            commands::pick_native_files,
            commands::get_native_selection,
            commands::clear_native_selection,
            // ============================================
            // MODULE 04: LOCAL DEVICE IDENTITY
            // ============================================
            commands::get_local_device,
            // ============================================
            // MODULE 04: NETWORK DISCOVERY
            // ============================================
            commands::get_local_interfaces,
            commands::scan_nearby_devices,
            // ============================================
            // MODULE 04: LEGACY PAIRING-ONLY RECEIVER
            // ============================================
            commands::start_offline_receiver,
            commands::get_offline_receiver_status,
            commands::cancel_offline_receiver,
            commands::pair_offline_device,
            // ============================================
            // MODULE 05: RECEIVE DESTINATION
            // ============================================
            commands::pick_receive_directory,
            commands::get_receive_directory,
            commands::clear_receive_directory,
            // ============================================
            // MODULE 05: ACTUAL FILE TRANSMISSION
            // ============================================
            commands::start_file_sender,
            commands::start_file_receiver,
            // ============================================
            // MODULE 05: REAL TRANSFER PROGRESS
            // ============================================
            commands::get_transfer_status,
            commands::cancel_transfer,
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
        // START HYPERTRANSFER DESKTOP APPLICATION
        // ====================================================
        .run(tauri::generate_context!())
        .expect("HyperTransfer could not start");
}
