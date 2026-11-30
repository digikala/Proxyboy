//! Application state shared by the app and the MCP server.
//!
//! Every operation of the web UI's `Backend` interface (`src/lib/backend.ts`) that does
//! more than read the engine is a method here; the GPUI bridge calls them.

use crate::files::{load_store, load_update_prefs, save_json};
use crate::mcp::{McpPrefs, McpServer, McpStatus};
use crate::stream::{replay, Batcher, BATCH_WINDOW};
use crate::system::{self, adb, simctl, system_proxy, trust};
use crate::update::UpdatePrefs;
use reroute_core::flow::FlowEvent;
use reroute_core::rules::MockTarget;
use reroute_core::{DeviceList, Engine, EngineStatus, KvEntry, Rules, SearchScope, Settings};
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;

/// The data folder's folder of editor-managed mock files.
pub const MOCKS_DIR: &str = "mocks";

/// The script store is saved on change, but not more often than this: scripts may write
/// on every request.
pub const STORE_SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// The engine's status plus what only the desktop shell knows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyStatus {
    #[serde(flatten)]
    pub engine: EngineStatus,
    pub system_proxy_enabled: bool,
}

/// The root certificate and whether this machine trusts it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaInfo {
    pub cert_path: String,
    pub fingerprint: String,
    pub not_after: String,
    pub common_name: String,
    pub trusted_on_mac: bool,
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
    /// Puts the saved script store into the engine, so scripts see what the last run
    /// left (the settings, rules and devices are loaded by the front end that opens the
    /// engine). Must be called before [`Core::keep_store_saved`].
    pub fn new(engine: Arc<Engine>, data_dir: PathBuf) -> Self {
        engine.kv().restore(load_store(&data_dir));
        Self {
            engine,
            data_dir,
            rules_write: Arc::default(),
        }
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
    /// Must be called inside the tokio runtime.
    pub fn keep_devices_saved(
        &self,
        on_change: impl Fn(&DeviceList) + Send + 'static,
    ) -> JoinHandle<()> {
        let devices = Arc::clone(self.engine.devices());
        let file = self.devices_file();
        // Subscribed before the first save, so a change in between is not missed.
        let mut changes = devices.subscribe();
        tokio::spawn(async move {
            loop {
                let list = devices.snapshot();
                if let Err(err) = save_json(&file, &list) {
                    tracing::error!("could not save the paired devices: {err}");
                }
                on_change(&list);
                if changes.changed().await.is_err() {
                    break;
                }
            }
        })
    }

    /// The key-value store scripts share.
    pub fn store_file(&self) -> PathBuf {
        self.data_dir.join("store.json")
    }

    /// Saves the script store after every change, at most once per
    /// [`STORE_SAVE_INTERVAL`], and calls `on_change` for every change as it happens so a
    /// panel can refresh. Scripts write to the store inside the engine, so its own signal
    /// is followed instead of saving from the places that change it. Expired entries are
    /// swept before each save. Must be called inside the tokio runtime.
    pub fn keep_store_saved(&self, on_change: impl Fn() + Send + 'static) -> JoinHandle<()> {
        let kv = Arc::clone(self.engine.kv());
        let file = self.store_file();
        let mut changes = kv.subscribe();
        tokio::spawn(async move {
            let save = |label: &str| {
                kv.sweep();
                if let Err(err) = save_json(&file, &kv.snapshot()) {
                    tracing::error!("could not save the script store {label}: {err}");
                }
            };
            let mut last_save: Option<tokio::time::Instant> = None;
            loop {
                if changes.changed().await.is_err() {
                    break;
                }
                on_change();
                // Wait out the rest of the interval, still passing changes on.
                if let Some(last) = last_save {
                    let pause = tokio::time::sleep_until(last + STORE_SAVE_INTERVAL);
                    tokio::pin!(pause);
                    loop {
                        tokio::select! {
                            () = &mut pause => break,
                            changed = changes.changed() => {
                                if changed.is_err() {
                                    break;
                                }
                                on_change();
                            }
                        }
                    }
                }
                // Sweeping counts as a change; take it so it does not trigger another save.
                changes.mark_unchanged();
                save("after a change");
                changes.mark_unchanged();
                last_save = Some(tokio::time::Instant::now());
            }
        })
    }

    /// Saves the script store now, for quitting: a change made within the last
    /// [`STORE_SAVE_INTERVAL`] may not be on disk yet.
    pub fn save_store(&self) -> Result<(), String> {
        let kv = self.engine.kv();
        kv.sweep();
        save_json(&self.store_file(), &kv.snapshot())
    }

    /// Folder holding files written by the built-in mock editor.
    pub fn mocks_dir(&self) -> PathBuf {
        self.data_dir.join(MOCKS_DIR)
    }

    /// Present while Reroute is the system proxy; holds the settings to restore.
    pub fn system_proxy_backup(&self) -> PathBuf {
        crate::files::system_proxy_backup(&self.data_dir)
    }

    pub fn status_with(&self, engine: EngineStatus) -> ProxyStatus {
        ProxyStatus {
            engine,
            system_proxy_enabled: system_proxy::is_enabled(&self.system_proxy_backup()),
        }
    }

    pub async fn status(&self) -> ProxyStatus {
        self.status_with(self.engine.status().await)
    }

    // ------------------------------------------------------------ capture

    /// Starts streaming flow events into `send`, collected over [`BATCH_WINDOW`]. The first
    /// batch replays everything already captured. The stream ends when `send` returns
    /// false. Must be called inside the tokio runtime.
    pub fn subscribe_flows(
        &self,
        mut send: impl FnMut(Vec<FlowEvent>) -> bool + Send + 'static,
    ) -> JoinHandle<()> {
        let store = Arc::clone(self.engine.store());
        tokio::spawn(async move {
            // Subscribe before the snapshot so nothing falls in between; duplicates are harmless.
            let mut events = store.subscribe();
            if !send(replay(&store)) {
                return;
            }
            let mut batcher = Batcher::default();
            loop {
                let mut lagged = false;
                match events.recv().await {
                    Ok(event) => batcher.push(event),
                    Err(RecvError::Lagged(_)) => lagged = true,
                    Err(RecvError::Closed) => return,
                }
                let window = tokio::time::sleep(BATCH_WINDOW);
                tokio::pin!(window);
                loop {
                    tokio::select! {
                        _ = &mut window => break,
                        next = events.recv() => match next {
                            Ok(event) => batcher.push(event),
                            Err(RecvError::Lagged(_)) => lagged = true,
                            Err(RecvError::Closed) => return,
                        },
                    }
                }
                let batch = if lagged {
                    // Events were dropped under load: resend the full state instead of a partial diff.
                    batcher.take();
                    replay(&store)
                } else {
                    batcher.take()
                };
                // The window was closed or reloaded; a new page subscribes again.
                if !send(batch) {
                    return;
                }
            }
        })
    }

    /// Ids of flows whose headers or (decoded) bodies contain the text, case-insensitively.
    pub async fn search_flows(
        &self,
        query: String,
        scope: SearchScope,
    ) -> Result<Vec<u64>, String> {
        let store = Arc::clone(self.engine.store());
        // Bodies are decompressed to be searched, which is too slow for an async worker.
        tokio::task::spawn_blocking(move || store.search(&query, scope))
            .await
            .map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ rules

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
        RulesEdit {
            rules: self.engine.rules().await,
            core: self,
            _writing: writing,
        }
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
                MockTarget::File {
                    path,
                    managed: true,
                } => Some(PathBuf::from(path)),
                _ => None,
            })
            .collect();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && !in_use.contains(&path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Saves content for a mock in the managed folder and returns the file's path.
    pub async fn write_mock_file(
        &self,
        rule_id: &str,
        content: &str,
        extension: &str,
    ) -> Result<String, String> {
        // Both parts end up in a file name, so only plain characters are allowed.
        let plain = |value: &str, max: usize| {
            !value.is_empty()
                && value.len() <= max
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        if !plain(rule_id, 64) || !plain(extension, 8) {
            return Err("Invalid rule id or file extension".to_string());
        }
        let dir = self.mocks_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;

        // The extension follows the content, so drop a previous file saved under another one.
        if let Ok(mut entries) = tokio::fs::read_dir(&dir).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                if entry.path().file_stem().and_then(|s| s.to_str()) == Some(rule_id) {
                    let _ = tokio::fs::remove_file(entry.path()).await;
                }
            }
        }
        let path = dir.join(format!("{rule_id}.{extension}"));
        tokio::fs::write(&path, content)
            .await
            .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
        Ok(path.to_string_lossy().into_owned())
    }

    // ------------------------------------------------------------ script store

    /// The store's live entries whose key starts with `prefix`, sorted; "" lists all.
    pub fn kv_entries(&self, prefix: &str) -> Vec<KvEntry> {
        self.engine.kv().entries(prefix)
    }

    /// Puts a value in the store, with an optional time to live.
    pub fn kv_set(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<(), String> {
        self.engine
            .kv()
            .set(key, value, ttl)
            .map_err(|err| err.to_string())
    }

    /// Drops a key. False when there was nothing under it.
    pub fn kv_delete(&self, key: &str) -> bool {
        self.engine.kv().delete(key)
    }

    pub fn kv_clear(&self) {
        self.engine.kv().clear();
    }

    // ------------------------------------------------------------ paired devices

    /// Takes a device off the list and returns the list as it is now. Its next request to
    /// a paired-only port gets 403.
    pub fn remove_device(&self, ip: &str) -> Result<DeviceList, String> {
        let devices = self.engine.devices();
        devices.remove(
            ip.parse()
                .map_err(|_| format!("{ip} is not an IP address"))?,
        );
        Ok(devices.snapshot())
    }

    /// Makes a new token, so earlier QR codes stop working. Paired devices stay paired.
    pub fn reset_pairing_token(&self) -> DeviceList {
        let devices = self.engine.devices();
        devices.reset_token();
        devices.snapshot()
    }

    // ------------------------------------------------------------ settings

    /// Saves the settings, applies them, and keeps the system proxy pointing at the
    /// proxy if the port moved.
    pub async fn save_settings(&self, settings: Settings) -> Result<ProxyStatus, String> {
        if settings.port == 0 {
            return Err("The proxy port must be between 1 and 65535".to_string());
        }
        save_json(&self.settings_file(), &settings)?;
        let port = settings.port;
        let status = self.engine.apply_settings(settings).await;

        // Keep the system proxy pointing at us if the port moved.
        let backup = self.system_proxy_backup();
        if status.running && system_proxy::is_enabled(&backup) {
            tokio::task::spawn_blocking(move || system_proxy::enable(&backup, port))
                .await
                .map_err(|e| e.to_string())??;
        }
        Ok(self.status_with(status))
    }

    // ------------------------------------------------------------ this machine

    pub async fn ca_info(&self) -> CaInfo {
        let ca = self.engine.ca();
        CaInfo {
            cert_path: ca.cert_path.to_string_lossy().into_owned(),
            fingerprint: ca.fingerprint.clone(),
            not_after: ca.not_after.clone(),
            common_name: ca.common_name.clone(),
            trusted_on_mac: trust::is_trusted(&ca.cert_path).await,
        }
    }

    /// Adds the root certificate to the login keychain and marks it trusted (macOS asks
    /// for a password).
    pub async fn install_ca_on_mac(&self) -> Result<CaInfo, String> {
        trust::install_and_trust(&self.engine.ca().cert_path).await?;
        Ok(self.ca_info().await)
    }

    pub async fn reveal_ca(&self) -> Result<(), String> {
        system::reveal(&self.engine.ca().cert_path).await
    }

    pub async fn set_system_proxy(&self, enabled: bool) -> Result<ProxyStatus, String> {
        let status = self.engine.status().await;
        if enabled && !status.running {
            return Err(
                "The proxy is not running, so it cannot be used as the system proxy".to_string(),
            );
        }
        let backup = self.system_proxy_backup();
        let port = status.port;
        tokio::task::spawn_blocking(move || {
            if enabled {
                system_proxy::enable(&backup, port)
            } else {
                system_proxy::disable(&backup)
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(self.status_with(status))
    }

    // ------------------------------------------------------------ Android

    pub async fn set_android_proxy(
        &self,
        serial: &str,
        enabled: bool,
    ) -> Result<Vec<adb::AndroidDevice>, String> {
        let port = self.engine.settings().await.port;
        if enabled {
            adb::set_proxy(serial, port).await?;
        } else {
            adb::clear_proxy(serial, port).await?;
        }
        adb::list_devices().await
    }

    pub async fn install_ca_on_android(&self, serial: &str) -> Result<String, String> {
        adb::push_certificate(serial, &self.engine.ca().cert_path).await
    }

    // ------------------------------------------------------------ iOS

    pub async fn install_ca_on_ios_simulator(&self, udid: &str) -> Result<(), String> {
        simctl::install_root_cert(udid, &self.engine.ca().cert_path).await
    }

    // ------------------------------------------------------------ updates

    pub fn update_prefs(&self) -> UpdatePrefs {
        load_update_prefs(&self.data_dir)
    }

    /// Saves the update preferences and returns them as stored. Does not touch the proxy.
    pub fn save_update_prefs(&self, prefs: UpdatePrefs) -> Result<UpdatePrefs, String> {
        let prefs = prefs.validated()?;
        save_json(&self.update_file(), &prefs)?;
        Ok(prefs)
    }

    // ------------------------------------------------------------ AI agents (MCP)

    /// Saves whether agents may connect and starts or stops the endpoint. Does not touch
    /// the proxy.
    pub async fn save_mcp_prefs(
        &self,
        mcp: &McpServer,
        prefs: McpPrefs,
    ) -> Result<McpStatus, String> {
        let prefs = prefs.validated()?;
        save_json(&self.mcp_file(), &prefs)?;
        Ok(mcp.apply(prefs).await)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{load_devices, load_rules, load_store};
    use serde_json::json;
    use std::path::Path;

    fn core_in(dir: &Path) -> Core {
        Core::new(
            Engine::new(dir, Settings::default(), Rules::default()).unwrap(),
            dir.to_path_buf(),
        )
    }

    fn managed_rule(id: &str, path: String) -> reroute_core::rules::MockRule {
        reroute_core::rules::MockRule {
            id: id.into(),
            name: id.into(),
            enabled: true,
            matcher: reroute_core::rules::matcher::Matcher {
                url: "a.test/*".into(),
                ..Default::default()
            },
            delay_ms: 0,
            target: MockTarget::File {
                path,
                managed: true,
            },
        }
    }

    #[tokio::test]
    async fn saved_rules_are_written_applied_and_orphaned_files_removed() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_in(dir.path());
        let kept = core.write_mock_file("kept", "{}", "json").await.unwrap();
        let orphan = core.write_mock_file("orphan", "{}", "json").await.unwrap();

        let rules = Rules {
            mocks: vec![managed_rule("kept", kept.clone())],
            ..Rules::default()
        };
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
        assert!(
            core.engine.rules().await.scripts_enabled,
            "a dropped edit changes nothing"
        );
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
        for (id, extension) in [
            ("../escape", "json"),
            ("ok", "j/son"),
            ("", "json"),
            ("ok", ""),
        ] {
            assert!(
                core.write_mock_file(id, "x", extension).await.is_err(),
                "{id:?}.{extension:?}"
            );
        }
        // Saving under another extension replaces the earlier file.
        core.write_mock_file("rule", "{}", "json").await.unwrap();
        let path = core.write_mock_file("rule", "text", "txt").await.unwrap();
        let files: Vec<_> = std::fs::read_dir(core.mocks_dir())
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        assert_eq!(files, [PathBuf::from(&path)]);
        assert_eq!(
            PathBuf::from(path),
            dir.path().join("mocks/rule.txt"),
            "new mock files go to mocks/"
        );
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

        core.engine
            .devices()
            .pair(&first.token, "192.168.1.44".parse().unwrap(), "Pixel")
            .unwrap();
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

    #[tokio::test]
    async fn the_script_store_is_saved_on_change_and_loaded_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let core = core_in(dir.path());
        assert!(core.kv_entries("").is_empty());
        let (seen, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let saving = core.keep_store_saved(move || {
            let _ = seen.send(());
        });

        // Nothing is saved until something changes.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!core.store_file().exists());

        core.kv_set("hits", json!(1), None).unwrap();
        changes.recv().await.unwrap();
        // The first change is saved straight away.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let saved = load_store(dir.path());
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].key, "hits");
        assert_eq!(saved.entries[0].value, json!(1));

        // A burst of changes within the interval is passed on at once and saved once,
        // within the window.
        core.kv_set("hits", json!(2), None).unwrap();
        core.kv_set("token", json!("t"), Some(Duration::from_secs(3600)))
            .unwrap();
        // The store's watch channel folds changes that land before the saver wakes
        // into one, so the burst is passed on at least once, not necessarily twice.
        changes.recv().await.unwrap();
        while changes.try_recv().is_ok() {}
        let started = std::time::Instant::now();
        loop {
            let saved = load_store(dir.path());
            if saved.entries.len() == 2 && saved.entries[0].value == json!(2) {
                break;
            }
            assert!(
                started.elapsed() < STORE_SAVE_INTERVAL + Duration::from_millis(500),
                "the change was not saved within the window: {saved:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(core.kv_delete("hits"));
        assert!(!core.kv_delete("hits"));
        changes.recv().await.unwrap();
        saving.abort();
        core.save_store().unwrap();
        let saved = load_store(dir.path());
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].key, "token");
        assert!(saved.entries[0].expires.is_some());

        // The next start reads the file back.
        let restarted = core_in(dir.path());
        assert_eq!(restarted.kv_entries(""), saved.entries);
        assert_eq!(restarted.engine.kv().get("token"), Some(json!("t")));
        restarted.kv_clear();
        assert!(restarted.kv_entries("").is_empty());
    }

    #[test]
    fn a_broken_store_file_loads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("store.json"), b"{ not json").unwrap();
        let core = core_in(dir.path());
        assert!(core.kv_entries("").is_empty());
        // A key past a limit is reported the way a script would see it.
        assert_eq!(
            core.kv_set("", json!(1), None),
            Err("A store key cannot be empty".to_owned())
        );
    }
}
