//! The files the app's state is saved to, in the data folder, and how they are read and
//! written.

use crate::mcp::McpPrefs;
use crate::update::UpdatePrefs;
use proxyboy_core::{DeviceList, Rules, Settings};
use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};

/// The largest file [`read_text_file`] opens.
const MAX_TEXT_FILE: u64 = 20 * 1024 * 1024;

pub fn system_proxy_backup(data_dir: &Path) -> PathBuf {
    data_dir.join("system-proxy-backup.json")
}

/// Reads a JSON file, falling back to defaults when it is missing or unreadable so a
/// damaged file never keeps the app from starting.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Writes JSON through a temporary file so a crash mid-write cannot leave half a file.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, json)
        .and_then(|_| std::fs::rename(&temporary, path))
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

pub fn load_settings(data_dir: &Path) -> Settings {
    load_json(&data_dir.join("settings.json"))
}

pub fn load_rules(data_dir: &Path) -> Rules {
    load_json(&data_dir.join("rules.json"))
}

pub fn load_devices(data_dir: &Path) -> DeviceList {
    load_json(&data_dir.join("devices.json"))
}

pub fn load_update_prefs(data_dir: &Path) -> UpdatePrefs {
    load_json::<UpdatePrefs>(&data_dir.join("update.json")).normalized()
}

pub fn load_mcp_prefs(data_dir: &Path) -> McpPrefs {
    load_json(&data_dir.join("mcp.json"))
}

/// Reads a mock file as text.
pub async fn read_text_file(path: String) -> Result<String, String> {
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|e| format!("Cannot open {path}: {e}"))?
        .len();
    if size > MAX_TEXT_FILE {
        return Err(format!(
            "{path} is too large to show in the editor ({} MB)",
            size / 1024 / 1024
        ));
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| format!("Cannot read {path}: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings {
            port: 8899,
            ssl_exclude: vec!["*.apple.com".into()],
            ..Settings::default()
        };
        save_json(&path, &settings).unwrap();
        assert_eq!(load_settings(dir.path()), settings);
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn missing_or_broken_files_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_settings(dir.path()), Settings::default());
        std::fs::write(dir.path().join("rules.json"), b"{ not json").unwrap();
        assert_eq!(load_rules(dir.path()), Rules::default());
    }

    #[test]
    fn update_preferences_survive_a_round_trip_and_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_update_prefs(dir.path()), UpdatePrefs::default());
        let prefs = UpdatePrefs {
            endpoint: "https://updates.example.com/api/latest".into(),
            auto_check: false,
        };
        save_json(&dir.path().join("update.json"), &prefs).unwrap();
        assert_eq!(load_update_prefs(dir.path()), prefs);
        // Saved with spaces or by hand: the address is tidied on the way in.
        std::fs::write(
            dir.path().join("update.json"),
            br#"{"endpoint": " http://10.0.0.5/api/latest "}"#,
        )
        .unwrap();
        assert_eq!(
            load_update_prefs(dir.path()),
            UpdatePrefs {
                endpoint: "http://10.0.0.5/api/latest".into(),
                auto_check: true
            }
        );
    }

    #[test]
    fn settings_from_an_older_version_keep_new_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), br#"{"port": 7000}"#).unwrap();
        let settings = load_settings(dir.path());
        assert_eq!(settings.port, 7000);
        assert_eq!(settings.max_flows, Settings::default().max_flows);
    }
}
