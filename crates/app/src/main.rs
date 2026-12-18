#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::path::PathBuf;

/// Configuración: primer argumento, `HOLOS_DESK_CONFIG` o `%APPDATA%\HolosServerDesk\config.toml`.
fn config_path() -> PathBuf {
    if let Some(arg) = std::env::args().nth(1) {
        return PathBuf::from(arg);
    }
    if let Some(var) = std::env::var_os("HOLOS_DESK_CONFIG") {
        return PathBuf::from(var);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    base.join("HolosServerDesk").join("config.toml")
}

fn main() -> Result<(), slint::PlatformError> {
    holos_server_app::run(config_path())
}
