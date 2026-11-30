//! The files the app's state is saved to, in the data folder, and how they are read and
//! written.

use crate::mcp::McpPrefs;
use crate::update::UpdatePrefs;
use reroute_core::{DeviceList, Rules, Settings};
use serde::{de::DeserializeOwned, Serialize};
use std::path::{Path, PathBuf};

/// The largest file [`read_text_file`] opens.
const MAX_TEXT_FILE: u64 = 20 * 1024 * 1024;

/// The data folder's name under the per-user data directory: `~/Library/Application
/// Support/Reroute` on macOS, `%APPDATA%\Reroute` on Windows, `~/.local/share/Reroute`
/// on Linux. Both front ends use it, so the command and the window share one folder.
pub const DATA_DIR_NAME: &str = "Reroute";

/// The folder's name before the product was renamed: the bundle identifier of the Tauri
/// app, which the GPUI app kept. [`data_dir`] moves that folder to [`DATA_DIR_NAME`] once,
/// so the files an earlier version saved are read and written where they are. This is the
/// only place the old name remains.
pub const OLD_DATA_DIR_NAME: &str = "com.proxyboy.desktop";

/// The root certificate's file names before the rename, and their names now.
const OLD_CA_FILES: [(&str, &str); 2] = [
    ("proxyboy-ca.pem", reroute_core::ca::CERT_FILE),
    ("proxyboy-ca.key", reroute_core::ca::KEY_FILE),
];

/// Where the app keeps its files, or `None` when the platform has no data directory.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|base| data_dir_in(&base))
}

/// The data folder under `base`. When it does not exist yet and the folder of the old
/// name does, the old one is renamed first; when that fails the new, empty folder is used
/// and the failure is logged, since nothing else can be done about it at startup.
pub fn data_dir_in(base: &Path) -> PathBuf {
    let dir = base.join(DATA_DIR_NAME);
    let old = base.join(OLD_DATA_DIR_NAME);
    if !dir.exists() && old.is_dir() {
        match std::fs::rename(&old, &dir) {
            Ok(()) => carry_over_ca(&dir),
            Err(err) => eprintln!(
                "Could not move the data folder {} to {}: {err}",
                old.display(),
                dir.display()
            ),
        }
    }
    dir
}

/// The root certificate's files under their old names, in a data folder that was just
/// moved. The engine looks for the new names (`reroute_core::ca::CERT_FILE`, `KEY_FILE`)
/// and would otherwise make a new certificate, which every device would have to trust
/// again. A file that cannot be renamed is left; the engine then starts afresh.
fn carry_over_ca(dir: &Path) {
    let ca = dir.join("ca");
    for (old, new) in OLD_CA_FILES {
        let (from, to) = (ca.join(old), ca.join(new));
        if from.is_file() && !to.exists() {
            if let Err(err) = std::fs::rename(&from, &to) {
                eprintln!("Could not rename {} to {new}: {err}", from.display());
            }
        }
    }
}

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

#[cfg(test)]
mod data_dir_tests {
    use super::*;

    #[test]
    fn moves_the_old_folder_to_the_new_name_once() {
        let base = tempfile::tempdir().unwrap();
        let old = base.path().join(OLD_DATA_DIR_NAME);
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("rules.json"), "{}").unwrap();

        let dir = data_dir_in(base.path());
        assert_eq!(dir, base.path().join(DATA_DIR_NAME));
        assert!(!old.exists(), "the old folder is gone");
        assert_eq!(
            std::fs::read_to_string(dir.join("rules.json")).unwrap(),
            "{}"
        );

        // A second resolution finds the new folder and leaves it alone.
        assert_eq!(data_dir_in(base.path()), dir);
        assert!(dir.join("rules.json").exists());
    }

    #[test]
    fn the_certificate_keeps_its_identity_across_the_move() {
        let base = tempfile::tempdir().unwrap();
        let ca = base.path().join(OLD_DATA_DIR_NAME).join("ca");
        std::fs::create_dir_all(&ca).unwrap();
        std::fs::write(ca.join("proxyboy-ca.pem"), "cert").unwrap();
        std::fs::write(ca.join("proxyboy-ca.key"), "key").unwrap();

        let dir = data_dir_in(base.path());
        let ca = dir.join("ca");
        assert_eq!(
            std::fs::read_to_string(ca.join(reroute_core::ca::CERT_FILE)).unwrap(),
            "cert"
        );
        assert_eq!(
            std::fs::read_to_string(ca.join(reroute_core::ca::KEY_FILE)).unwrap(),
            "key"
        );
        assert!(!ca.join("proxyboy-ca.pem").exists());
    }

    #[test]
    fn leaves_both_alone_when_the_new_folder_exists() {
        let base = tempfile::tempdir().unwrap();
        let (old, new) = (
            base.path().join(OLD_DATA_DIR_NAME),
            base.path().join(DATA_DIR_NAME),
        );
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("rules.json"), "old").unwrap();
        std::fs::create_dir(&new).unwrap();
        std::fs::write(new.join("rules.json"), "new").unwrap();

        assert_eq!(data_dir_in(base.path()), new);
        assert_eq!(
            std::fs::read_to_string(old.join("rules.json")).unwrap(),
            "old"
        );
        assert_eq!(
            std::fs::read_to_string(new.join("rules.json")).unwrap(),
            "new"
        );
    }

    #[test]
    fn names_the_new_folder_without_creating_it_when_neither_exists() {
        let base = tempfile::tempdir().unwrap();
        let dir = data_dir_in(base.path());
        assert_eq!(dir, base.path().join(DATA_DIR_NAME));
        assert!(!dir.exists());
        assert!(!base.path().join(OLD_DATA_DIR_NAME).exists());
    }

    #[test]
    fn ignores_an_old_name_that_is_a_file() {
        let base = tempfile::tempdir().unwrap();
        std::fs::write(base.path().join(OLD_DATA_DIR_NAME), "not a folder").unwrap();
        let dir = data_dir_in(base.path());
        assert!(!dir.exists());
        assert!(base.path().join(OLD_DATA_DIR_NAME).is_file());
    }
}
