#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::path::PathBuf;

/// Carpeta de configuración: primer argumento, `HOLOS_DESK_DIR` o `%APPDATA%\HolosServerDesk`.
fn config_dir() -> PathBuf {
    if let Some(arg) = std::env::args().nth(1) {
        return PathBuf::from(arg);
    }
    if let Some(var) = std::env::var_os("HOLOS_DESK_DIR") {
        return PathBuf::from(var);
    }
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("HolosServerDesk")
}

fn main() -> Result<(), slint::PlatformError> {
    holos_server_app::run(config_dir())
}
