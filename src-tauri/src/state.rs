//! Application state shared by the commands and the MCP server, and the files it is saved to.

use crate::mcp::{McpPrefs, McpServer};
use crate::system::system_proxy;
use crate::update::UpdatePrefs;
use proxy_core::rules::MockTarget;
use proxy_core::{DeviceList, Engine, EngineStatus, Rules, Settings};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tauri::async_runtime::JoinHandle;

/// The data folder's folder of editor-managed mock files.
pub const MOCKS_DIR: &str = "mocks";

/// The engine's status plus what only the desktop shell knows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyStatus {
    #[serde(flatten)]
    pub engine: EngineStatus,
    pub system_proxy_enabled: bool,
}

/// The engine and its data folder: everything that is not tied to the window. The
/// commands and the MCP server both work through it, so a change made by either is
/// saved and applied the same way.
#[derive(Clone)]
pub struct Core {
    pub engine: Arc<Engine>,
    pub data_dir: PathBuf,
    /// Held while the rules are read, changed and saved, so two writers cannot interleave.
    rules_write: Arc<tokio::sync::Mutex<()>>,
}

impl Core {
    pub fn new(engine: Arc<Engine>, data_dir: PathBuf) -> Self {
        Self { engine, data_dir, rules_write: Arc::default() }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn rules_file(&self) -> PathBuf {
        self.data_dir.join("rules.json")
    }

    /// Update preferences: the endpoint and whether to check automatically.
    pub fn update_file(&self) -> PathBuf {
        self.data_dir.join("update.json")
    }

    /// Whether AI agents may connect, and on which port.
    pub fn mcp_file(&self) -> PathBuf {
        self.data_dir.join("mcp.json")
    }

    /// The pairing token and the devices paired to use exposed ports.
    pub fn devices_file(&self) -> PathBuf {
        self.data_dir.join("devices.json")
    }

    /// Saves the paired devices now and after every change, and hands each version to
    /// `on_change`. Pairing happens inside the engine, when a device asks for it, so the
    /// engine's own list is followed instead of saving from the places that change it.
    pub fn keep_devices_saved(&self, on_change: impl Fn(&DeviceList) + Send + 'static) -> JoinHandle<()> {
        let devices = Arc::clone(self.engine.devices());
        let file = self.devices_file();
        // Subscribed before the first save, so a change in between is not missed.
        let mut changes = devices.subscribe();
        tauri::async_runtime::spawn(async move {
            loop {
                let list = devices.snapshot();
                if let Err(err) = save_json(&file, &list) {
                    eprintln!("could not save the paired devices: {err}");
                }
                on_change(&list);
                if changes.changed().await.is_err() {
                    break;
                }
            }
        })
    }

    /// Folder holding files written by the built-in mock editor.
    pub fn mocks_dir(&self) -> PathBuf {
        self.data_dir.join(MOCKS_DIR)
    }

    /// Present while Proxyboy is the system proxy; holds the settings to restore.
    pub fn system_proxy_backup(&self) -> PathBuf {
        system_proxy_backup(&self.data_dir)
    }

    pub fn status_with(&self, engine: EngineStatus) -> ProxyStatus {
        ProxyStatus { engine, system_proxy_enabled: system_proxy::is_enabled(&self.system_proxy_backup()) }
    }

    pub async fn status(&self) -> ProxyStatus {
        self.status_with(self.engine.status().await)
    }

    /// Saves a whole rule set and applies it.
    pub async fn save_rules(&self, rules: Rules) -> Result<ProxyStatus, String> {
        let _writing = self.rules_write.lock().await;
        self.store_rules(rules).await
    }

    /// Starts a change to the current rules. Nobody else can save until the returned
    /// value is committed or dropped, so the change cannot be lost to a save that
    /// happens in between.
    pub async fn edit_rules(&self) -> RulesEdit<'_> {
        let writing = self.rules_write.lock().await;
        RulesEdit { rules: self.engine.rules().await, core: self, _writing: writing }
    }

    async fn store_rules(&self, rules: Rules) -> Result<ProxyStatus, String> {
        save_json(&self.rules_file(), &rules)?;
        self.remove_orphaned_mock_files(&rules);
        let status = self.engine.apply_rules(rules).await;
        Ok(self.status_with(status))
    }

    /// Deletes editor-managed files whose rule no longer exists. Files the user picked
    /// themselves live elsewhere and are never touched.
    fn remove_orphaned_mock_files(&self, rules: &Rules) {
        let dir = self.mocks_dir();
        let in_use: Vec<_> = rules
            .mocks
            .iter()
            .filter_map(|rule| match &rule.target {
                MockTarget::File { path, managed: true } => Some(PathBuf::from(path)),
                _ => None,
            })
            .collect();
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && !in_use.contains(&path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Saves content for a mock in the managed folder and returns the file's path.
    pub async fn write_mock_file(&self, rule_id: &str, content: &str, extension: &str) -> Result<String, String> {
        // Both parts end up in a file name, so only plain characters are allowed.
        let plain = |value: &str, max: usize| !value.is_empty() && value.len() <= max && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !plain(rule_id, 64) || !plain(extension, 8) {
            return Err("Invalid rule id or file extension".to_string());
        }
        let dir = self.mocks_dir();
        tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;

        // The extension follows the content, so drop a previous file saved under another one.
        if let Ok(mut entries) = tokio::fs::read_dir(&dir).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                if entry.path().file_stem().and_then(|s| s.to_str()) == Some(rule_id) {
                    let _ = tokio::fs::remove_file(entry.path()).await;
                }
            }
        }
        let path = dir.join(format!("{rule_id}.{extension}"));
        tokio::fs::write(&path, content).await.map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }
}

/// The rules being changed; see [`Core::edit_rules`]. Dropping it changes nothing.
pub struct RulesEdit<'a> {
    pub rules: Rules,
    core: &'a Core,
    _writing: tokio::sync::MutexGuard<'a, ()>,
}

impl RulesEdit<'_> {
    /// Saves and applies the changed rules; returns them with the resulting status.
    pub async fn commit(self) -> Result<(Rules, ProxyStatus), String> {
        let status = self.core.store_rules(self.rules.clone()).await?;
        Ok((self.rules, status))
    }
}

pub struct AppState {
    pub core: Core,
    pub mcp: Arc<McpServer>,
    /// Running flow streams, by subscription id.
    pub subscriptions: Mutex<HashMap<u64, JoinHandle<()>>>,
    pub next_subscription: AtomicU64,
}

pub fn system_proxy_backup(data_dir: &Path) -> PathBuf {
    data_dir.join("system-proxy-backup.json")
}

/// Reads a JSON file, falling back to defaults when it is missing or unreadable so a
/// damaged file never keeps the app from starting.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Writes JSON through a temporary file so a crash mid-write cannot leave half a file.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, json).and_then(|_| std::fs::rename(&temporary, path)).map_err(|e| format!("Cannot write {}: {e}", path.display()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let settings = Settings { port: 8899, ssl_exclude: vec!["*.apple.com".into()], ..Settings::default() };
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
        let prefs = UpdatePrefs { endpoint: "https://updates.example.com/api/latest".into(), auto_check: false };
        save_json(&dir.path().join("update.json"), &prefs).unwrap();
        assert_eq!(load_update_prefs(dir.path()), prefs);
        // Saved with spaces or by hand: the address is tidied on the way in.
        std::fs::write(dir.path().join("update.json"), br#"{"endpoint": " http://10.0.0.5/api/latest "}"#).unwrap();
        assert_eq!(load_update_prefs(dir.path()), UpdatePrefs { endpoint: "http://10.0.0.5/api/latest".into(), auto_check: true });
    }

    fn core_in(dir: &Path) -> Core {
        Core::new(Engine::new(dir, Settings::default(), Rules::default()).unwrap(), dir.to_path_buf())
    }

    fn managed_rule(id: &str, path: String) -> proxy_core::rules::MockRule {
        proxy_core::rules::MockRule {
            id: id.into(),
            name: id.into(),
            enabled: true,
            matcher: proxy_core::rules::matcher::Matcher { url: "a.test/*".into(), ..Default::default() },
            delay_ms: 0,
            target: MockTarget::File { path, managed: true },
        }
    }

    #[tokio::test]
    async fn saved_rules_are_written_applied_and_orphaned_files_removed() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_in(dir.path());
        let kept = core.write_mock_file("kept", "{}", "json").await.unwrap();
        let orphan = core.write_mock_file("orphan", "{}", "json").await.unwrap();

        let rules = Rules { mocks: vec![managed_rule("kept", kept.clone())], ..Rules::default() };
        core.save_rules(rules.clone()).await.unwrap();

        assert_eq!(load_rules(dir.path()), rules);
        assert_eq!(core.engine.rules().await, rules);
        assert!(Path::new(&kept).exists());
        assert!(!Path::new(&orphan).exists());
    }

    #[tokio::test]
    async fn an_edit_is_saved_on_commit_and_dropped_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_in(dir.path());

        let mut edit = core.edit_rules().await;
        edit.rules.scripts_enabled = false;
        drop(edit);
        assert!(core.engine.rules().await.scripts_enabled, "a dropped edit changes nothing");
        assert!(!core.rules_file().exists());

        let mut edit = core.edit_rules().await;
        edit.rules.scripts_enabled = false;
        let (rules, _status) = edit.commit().await.unwrap();
        assert!(!rules.scripts_enabled);
        assert_eq!(core.engine.rules().await, rules);
        assert_eq!(load_rules(dir.path()), rules);
    }

    #[tokio::test]
    async fn mock_file_names_are_kept_plain() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_in(dir.path());
        for (id, extension) in [("../escape", "json"), ("ok", "j/son"), ("", "json"), ("ok", "")] {
            assert!(core.write_mock_file(id, "x", extension).await.is_err(), "{id:?}.{extension:?}");
        }
        // Saving under another extension replaces the earlier file.
        core.write_mock_file("rule", "{}", "json").await.unwrap();
        let path = core.write_mock_file("rule", "text", "txt").await.unwrap();
        let files: Vec<_> = std::fs::read_dir(core.mocks_dir()).unwrap().flatten().map(|entry| entry.path()).collect();
        assert_eq!(files, [PathBuf::from(&path)]);
        assert_eq!(PathBuf::from(path), dir.path().join("mocks/rule.txt"), "new mock files go to mocks/");
    }

    #[tokio::test]
    async fn paired_devices_are_saved_as_they_change_and_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_in(dir.path());
        let (seen, mut versions) = tokio::sync::mpsc::unbounded_channel();
        let saving = core.keep_devices_saved(move |list| {
            let _ = seen.send(list.clone());
        });

        // The token made at startup is saved straight away, so a restart keeps it.
        let first = versions.recv().await.unwrap();
        assert_eq!(first, core.engine.devices().snapshot());
        assert!(!first.token.is_empty() && first.devices.is_empty());
        assert_eq!(load_devices(dir.path()), first);

        core.engine.devices().pair(&first.token, "192.168.1.44".parse().unwrap(), "Pixel").unwrap();
        let second = versions.recv().await.unwrap();
        assert_eq!(second.devices[0].name, "Pixel");
        assert_eq!(load_devices(dir.path()), second);
        saving.abort();

        // The next start puts the saved list back into a new engine.
        let dir2 = tempfile::tempdir().unwrap();
        let restarted = core_in(dir2.path());
        restarted.engine.devices().restore(load_devices(dir.path()));
        assert_eq!(restarted.engine.devices().snapshot(), second);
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
