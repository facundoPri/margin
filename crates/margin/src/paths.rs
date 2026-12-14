//! Locations under `~/Library/Application Support/Margin/`.
//! `MARGIN_HOME` overrides the root (tests, screenshots, demos).

use std::path::PathBuf;

pub fn support_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MARGIN_HOME") {
        return PathBuf::from(dir);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Margin")
}
pub fn notes_dir() -> PathBuf {
    support_dir().join("notes")
}
pub fn settings_file() -> PathBuf {
    support_dir().join("settings.json")
}
pub fn state_file() -> PathBuf {
    support_dir().join("state.json")
}
pub fn rates_file() -> PathBuf {
    support_dir().join("rates.json")
}
