use crate::files::{SelectionMetadata, SelectionState};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

// Application information
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
    transfer_engine_ready: bool,
}

// Return application information to the frontend
#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "HyperTransfer",
        version: env!("CARGO_PKG_VERSION"),
        transfer_engine_ready: false,
    }
}

// Open the native file picker
#[tauri::command]
pub async fn pick_native_files(
    app: AppHandle,
) -> Result<Option<SelectionMetadata>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .set_title("Choose files to send")
            .blocking_pick_files()
        else {
            return Ok(None);
        };

        // Handle an empty selection
        if picked.is_empty() {
            return Ok(None);
        }

        // Convert selected files into native paths
        let paths = picked
            .into_iter()
            .map(|file| {
                file.into_path()
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<PathBuf>, String>>()?;

        // Inspect and store selected file metadata
        let selected = app
            .state::<SelectionState>()
            .replace(paths);

        selected.map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

// Retrieve currently selected files
#[tauri::command]
pub fn get_native_selection(
    state: State<'_, SelectionState>,
) -> Result<Option<SelectionMetadata>, String> {
    state.snapshot()
}

// Clear currently selected files
#[tauri::command]
pub fn clear_native_selection(
    state: State<'_, SelectionState>,
) -> Result<(), String> {
    state.clear()
}

// Native file selection event structure
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectionEvent {
    selection: Option<SelectionMetadata>,
    error: Option<String>,
}

// Handle native drag-and-drop events
pub fn handle_native_drop(
    app: AppHandle,
    paths: Vec<PathBuf>,
) {
    // Prevent duplicate drag-and-drop events
    if !app.state::<SelectionState>().accept_drop(&paths) {
        return;
    }

    tauri::async_runtime::spawn_blocking(move || {
        let message = match app
            .state::<SelectionState>()
            .replace(paths)
        {
            Ok(selection) => SelectionEvent {
                selection: Some(selection),
                error: None,
            },

            Err(error) => SelectionEvent {
                selection: None,
                error: Some(error),
            },
        };

        // Notify the JavaScript frontend
        let _ = app.emit(
            "native-file-selection",
            message,
        );
    });
}

// Unit tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foundation_reports_no_real_transfer_engine() {
        let info = app_info();

        assert_eq!(info.name, "HyperTransfer");
        assert!(!info.transfer_engine_ready);
    }
}