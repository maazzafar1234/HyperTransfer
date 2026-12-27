//! Tauri desktop entry point. The transfer engine is introduced module by module.

mod commands;
mod discovery;
mod optimization;
mod protocol;
mod security;
mod storage;
mod transfer;

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![commands::app_info])
        .run(tauri::generate_context!())
        .expect("HyperTransfer could not start");
}
