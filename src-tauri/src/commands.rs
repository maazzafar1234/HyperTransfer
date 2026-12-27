//! Native commands exposed to the trusted local UI.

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
