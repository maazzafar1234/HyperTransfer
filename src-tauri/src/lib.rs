use tauri::{
    DragDropEvent,
    Manager,
    WebviewEvent,
    WindowEvent,
};

// Register backend modules
mod commands;
mod discovery;
mod files;
mod optimization;
mod protocol;
mod security;
mod storage;
mod transfer;

// Initialize HyperTransfer
pub fn run() {
    tauri::Builder::default()

        // Register native dialog plugin
        .plugin(tauri_plugin_dialog::init())

        // Initialize shared file selection state
        .manage(files::SelectionState::default())

        // Register frontend-accessible Rust commands
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::pick_native_files,
            commands::get_native_selection,
            commands::clear_native_selection
        ])

        // Handle native window drag-and-drop events
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::DragDrop(
                    DragDropEvent::Drop { paths, .. }
                ) = event {
                    commands::handle_native_drop(
                        window.app_handle().clone(),
                        paths.clone(),
                    );
                }
            }
        })

        // Handle native WebView drag-and-drop events
        .on_webview_event(|webview, event| {
            if webview.label() == "main" {
                if let WebviewEvent::DragDrop(
                    DragDropEvent::Drop { paths, .. }
                ) = event {
                    commands::handle_native_drop(
                        webview.app_handle().clone(),
                        paths.clone(),
                    );
                }
            }
        })

        // Launch the desktop application
        .run(tauri::generate_context!())

        // Handle application startup errors
        .expect("HyperTransfer could not start");
}