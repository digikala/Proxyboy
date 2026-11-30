//! The engine beside the loop. Ported from `crates/reroute-app/src/bridge.rs` (startup,
//! external changes, the flow stream, the system proxy restored on quit, and the `Host`
//! methods, each calling `Core` as the app does) with gpui's executor taken out
//! (ARCHITECTURE.md D2).
//!
//! The app's `Host` methods hand back futures a view awaits. Here every method spawns its
//! future on tokio and returns at once; the answer arrives on the loop's results channel
//! as one `HostResult`, which `Model::update` applies. Nothing in the loop awaits a host
//! call, and a future that panics comes back as an error, as `bridge::run` does.

// The views and screens of WP5 onwards call most of these.
#![allow(dead_code)]

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reroute_core::flow::FlowEvent;
use reroute_core::rules::{redirect, RedirectRule};
use reroute_core::{DeviceList, Engine, Rules, SearchScope, Settings};
use reroute_host::cli;
pub use reroute_host::cli::CLI_LINK;
use reroute_host::files;
use reroute_host::mcp::{Change, McpPrefs, McpServer, Notify};
use reroute_host::system::system_proxy;
use reroute_host::update::{self, UpdateDownload, UpdatePrefs};
use reroute_host::{Core, ProxyStatus};
use reroute_logic::mock_traffic::Mock;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::msg::{HostRequest, HostResult, Loaded};

/// The name of the runtime's threads: a panic there is caught by tokio, which `crash` and
/// the terminal's hook tell apart from one that ends the command. Defined beside the
/// hook, which the widget gallery compiles without this module.
pub use crate::terminal::ENGINE_THREAD;

/// The multi-thread runtime the engine and every host call run on. The loop itself runs
/// on the main thread, in `block_on`.
pub fn start_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name(ENGINE_THREAD)
        .build()
}

/// Where the app keeps its files (`~/Library/Application Support/Reroute` on macOS,
/// `~/.local/share/Reroute` on Linux), shared with the window. The host moves the folder
/// of an earlier version to this name once.
pub fn data_dir() -> Option<PathBuf> {
    reroute_host::files::data_dir()
}

/// Under `--mock` the system proxy switch is the mock's flag, not the machine's.
fn with_mock_proxy(mut status: ProxyStatus, mock: &Option<Arc<Mock>>) -> ProxyStatus {
    if let Some(mock) = mock {
        status.system_proxy_enabled = mock.system_proxy_enabled();
    }
    status
}

/// The engine, the MCP endpoint and the way back to the loop.
pub struct Host {
    pub core: Core,
    pub mcp: Arc<McpServer>,
    /// `--mock`: generated traffic and a pretend update server in place of the engine's
    /// flows and the real update check. Everything else stays real.
    pub mock: Option<Arc<Mock>>,
    runtime: Handle,
    results: UnboundedSender<HostResult>,
}

/// What the loop reads besides the terminal: the host's answers, what an agent changed,
/// and the paired devices as the engine's list changes. The flow stream gets its channel
/// once the first load succeeded (`Host::start_flow_stream`).
pub struct Channels {
    pub results: UnboundedReceiver<HostResult>,
    pub changes: UnboundedReceiver<Change>,
    pub devices: UnboundedReceiver<DeviceList>,
    /// The script store changed: one `()` per change, which the loop folds into one
    /// `HostResult::KvChanged`.
    pub store: UnboundedReceiver<()>,
}

/// `start_host` of the app, before the terminal is taken over: puts back a system proxy
/// left by a run that ended without cleanup, starts the engine and the MCP endpoint, and
/// follows the paired devices. A busy port is not fatal: the screen shows the error. Only
/// a data folder that cannot be used, or a root certificate that cannot be made, stops
/// the command. `port` is `--port`: this run listens there, the saved settings stay.
pub fn start_host(
    runtime: &Handle,
    data_dir: &Path,
    mock: Option<Arc<Mock>>,
    port: Option<u16>,
) -> Result<(Host, Channels), String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|err| format!("Cannot create {}: {err}", data_dir.display()))?;

    // If the last run ended without cleanup, the machine still points at a dead proxy.
    let backup = files::system_proxy_backup(data_dir);
    // Under --mock nothing leaves the command, so there is nothing of ours to put back.
    if mock.is_none() && system_proxy::is_enabled(&backup) {
        if let Err(err) = system_proxy::disable(&backup) {
            // The terminal is not taken over yet.
            eprintln!("could not restore the system proxy settings: {err}");
        }
    }

    let mut settings = files::load_settings(data_dir);
    if let Some(port) = port {
        settings.port = port;
    }
    let engine = Engine::new(data_dir, settings, files::load_rules(data_dir))
        .map_err(|err| err.to_string())?;
    // Before any port opens, so a paired device is never turned away at startup.
    engine.devices().restore(files::load_devices(data_dir));
    runtime.block_on(engine.start());

    let core = Core::new(engine, data_dir.to_path_buf());
    let (devices_tx, devices) = unbounded_channel();
    {
        // reroute_host spawns its tasks with tokio, so the watch starts inside the runtime.
        let _inside_runtime = runtime.enter();
        core.keep_devices_saved(move |list| {
            // Closed only when the command is quitting.
            let _ = devices_tx.send(list.clone());
        });
    }
    // `store.json` is written on change, and the Store panel follows the same signal.
    let (store_tx, store) = unbounded_channel();
    {
        let _inside_runtime = runtime.enter();
        core.keep_store_saved(move || {
            // Closed only when the command is quitting.
            let _ = store_tx.send(());
        });
    }
    // The screen only learns about its own changes from the calls it makes; what an
    // agent changes has to be pushed to it.
    let (changes_tx, changes) = unbounded_channel();
    let notify_mock = mock.clone();
    let notify: Notify = Arc::new(move |change| {
        // Flows made from now on are tagged against what an agent saved.
        let change = match (&notify_mock, change) {
            (Some(mock), Change::Rules { rules, status }) => {
                mock.set_rules(rules.clone());
                Change::Rules {
                    status: with_mock_proxy(status, &Some(mock.clone())),
                    rules,
                }
            }
            (_, change) => change,
        };
        let _ = changes_tx.send(change);
    });
    let mcp = {
        let _inside_runtime = runtime.enter();
        Arc::new(McpServer::new(core.clone(), notify))
    };
    // Like the proxy's port, a busy one is shown in Settings instead of being fatal.
    runtime.block_on(mcp.apply(files::load_mcp_prefs(&core.data_dir)));

    let (results_tx, results) = unbounded_channel();
    Ok((
        Host {
            core,
            mcp,
            mock,
            runtime: runtime.clone(),
            results: results_tx,
        },
        Channels {
            results,
            changes,
            devices,
            store,
        },
    ))
}

impl Host {
    /// Runs `fut` on tokio and sends `answer(result)` to the loop. A panic in `fut` is an
    /// error, the way a failed command rejected in the web UI.
    fn spawn<F, T>(
        &self,
        fut: F,
        answer: impl FnOnce(Result<T, String>) -> HostResult + Send + 'static,
    ) where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let results = self.results.clone();
        let task = self.runtime.spawn(fut);
        self.runtime.spawn(async move {
            let result = task.await.map_err(|err| err.to_string());
            // Nobody listens once the loop has ended; that is fine.
            let _ = results.send(answer(result));
        });
    }

    /// `spawn` for a call that fails on its own: one error for both ways of failing.
    fn spawn_fallible<F, T>(
        &self,
        fut: F,
        answer: impl FnOnce(Result<T, String>) -> HostResult + Send + 'static,
    ) where
        F: Future<Output = Result<T, String>> + Send + 'static,
        T: Send + 'static,
    {
        self.spawn(fut, move |result| answer(result.and_then(|inner| inner)));
    }

    /// An answer that needs no task: the call is quick and synchronous in the app too.
    fn answer(&self, result: HostResult) {
        let _ = self.results.send(result);
    }

    /// Sends what the model asked for while applying a message (`Model::take_requests`).
    pub fn send(&self, request: HostRequest) {
        match request {
            HostRequest::GetRules => self.get_rules(),
            HostRequest::Search { query, scope } => self.search_flows(query, scope),
            HostRequest::LoadUpdatePrefs => self.load_update_prefs(),
            HostRequest::UpdateCheck {
                endpoint,
                automatic,
            } => self.check_for_update(endpoint, automatic),
            HostRequest::DownloadUpdate(download) => self.download_update(download),
            HostRequest::RevealDownloadedUpdate(path) => self.reveal_downloaded_update(path),
            HostRequest::GetStatus => self.get_status(),
            HostRequest::ClearFlows(ids) => self.clear_flows(ids),
            HostRequest::SetCapturing(capturing) => self.set_capturing(capturing),
            HostRequest::GetFlow(id) => self.get_flow(id),
            HostRequest::ReadTextFile(path) => self.read_text_file(path),
            HostRequest::SaveRulesTagged(rules, tag) => self.save_rules(rules, move |result| {
                HostResult::RulesSavedTagged(tag, result)
            }),
            HostRequest::WriteMockFile(rule_id, content, extension) => {
                self.write_mock_file(rule_id, content, extension, HostResult::MockFileWritten)
            }
            HostRequest::WriteMockFileTagged(rule_id, content, extension, tag) => self
                .write_mock_file(rule_id, content, extension, move |written| {
                    HostResult::MockFileWrittenTagged(tag, written)
                }),
            HostRequest::GetMcpStatus => self.get_mcp_status(),
            HostRequest::SaveMcpPrefs(prefs) => self.save_mcp_prefs(prefs),
            HostRequest::SaveSettings(settings) => self.save_settings(settings),
            HostRequest::GetCaInfo => self.get_ca_info(),
            HostRequest::InstallCaOnMac => self.install_ca_on_mac(),
            HostRequest::RevealCa => self.reveal_ca(),
            HostRequest::SetSystemProxy(enabled) => self.set_system_proxy(enabled),
            HostRequest::ListAndroidDevices => self.list_android_devices(),
            HostRequest::SetAndroidProxy(serial, enabled) => {
                self.set_android_proxy(serial, enabled)
            }
            HostRequest::InstallCaOnAndroid(serial) => self.install_ca_on_android(serial),
            HostRequest::ListIosSimulators => self.list_ios_simulators(),
            HostRequest::InstallCaOnIosSimulator(udid) => self.install_ca_on_ios_simulator(udid),
            HostRequest::SaveUpdatePrefs(prefs) => self.save_update_prefs(prefs),
            HostRequest::InstallCli => self.install_cli(),
            HostRequest::GetScriptLogs(after) => self.get_script_logs(after),
            HostRequest::ClearScriptLogs => self.clear_script_logs(),
            HostRequest::PreviewRedirect(rule, url) => self.preview_redirect(&rule, &url),
            HostRequest::RemoveDevice(ip) => self.remove_device(&ip),
            HostRequest::ResetPairingToken => self.reset_pairing_token(),
            HostRequest::KvList => self.kv_list(),
            HostRequest::KvSet { key, value } => self.kv_set(key, value),
            HostRequest::KvDelete(key) => self.kv_delete(&key),
            HostRequest::KvClear => self.kv_clear(),
        }
    }

    /// Streams flow and trace line events to the loop for the rest of the run. The first
    /// batch replays everything captured so far; after a lag the whole state is sent
    /// again. Under `--mock` the events come down the mock's own channel.
    pub fn start_flow_stream(&self, flows: UnboundedSender<Vec<FlowEvent>>) {
        if let Some(mock) = self.mock.clone() {
            let events = mock.events();
            mock.start_live(&self.runtime);
            self.runtime.spawn(async move {
                while let Ok(batch) = events.recv().await {
                    if flows.send(batch).is_err() {
                        return;
                    }
                }
            });
            return;
        }
        let _inside_runtime = self.runtime.enter();
        // Sending fails once the loop has ended; the stream then ends.
        self.core
            .subscribe_flows(move |batch| flows.send(batch).is_ok());
    }

    /// `RunEvent::Exit` of the Tauri shell: leave the machine's network settings the way
    /// they were found. Runs after the terminal is given back, so its message is readable.
    pub fn restore_system_proxy_on_quit(&self) {
        // The mock never changed the machine's settings, so there is nothing to restore.
        if self.mock.is_none() {
            let backup = self.core.system_proxy_backup();
            if let Err(err) = system_proxy::disable(&backup) {
                eprintln!("could not restore the system proxy settings: {err}");
            }
        }
    }

    /// Writes the script store on the way out: a change of the last second may not be
    /// on disk yet. Runs after the terminal is given back, so its message is readable.
    pub fn save_store_on_quit(&self) {
        if let Err(err) = self.core.save_store() {
            eprintln!("could not save the script store: {err}");
        }
    }

    /// A diagnostic line for `tui.log`, trimmed as `frontend_log` trims what the web UI
    /// sends.
    pub fn log(level: &str, message: &str) {
        let level: String = level
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .take(8)
            .collect();
        let message: String = message.chars().take(2000).collect();
        match level.as_str() {
            "error" => tracing::error!(target: "ui", "{message}"),
            "warn" => tracing::warn!(target: "ui", "{message}"),
            "debug" => tracing::debug!(target: "ui", "{message}"),
            _ => tracing::info!(target: "ui", "{message}"),
        }
    }

    /// `AppModel::load`: status, rules and settings at once.
    pub fn load(&self) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn(
            async move {
                let (status, rules, settings) =
                    tokio::join!(core.status(), core.engine.rules(), core.engine.settings());
                Loaded {
                    status: with_mock_proxy(status, &mock),
                    rules,
                    settings,
                }
            },
            HostResult::Loaded,
        );
    }

    pub fn get_status(&self) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn(
            async move { with_mock_proxy(core.status().await, &mock) },
            HostResult::Status,
        );
    }

    pub fn get_flow(&self, id: u64) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn(
            async move {
                match mock {
                    Some(mock) => mock.get_flow(id),
                    None => core.engine.store().detail(id),
                }
            },
            move |detail| HostResult::FlowDetail {
                id,
                detail: detail.ok().flatten().map(Box::new),
            },
        );
    }

    /// Ids of flows whose headers or (decoded) bodies contain the text, case-insensitively.
    pub fn search_flows(&self, query: String, scope: SearchScope) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        let asked = query.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => Ok(mock.search(&query, scope)),
                    None => core.search_flows(query, scope).await,
                }
            },
            move |result| HostResult::Search {
                query: asked,
                scope,
                result,
            },
        );
    }

    /// Removes the given flows, or everything when ids is omitted. The store answers with
    /// events on the flow stream.
    pub fn clear_flows(&self, ids: Option<Vec<u64>>) {
        if let Some(mock) = &self.mock {
            return mock.clear(ids);
        }
        self.core.engine.store().clear(ids);
    }

    pub fn set_capturing(&self, capturing: bool) {
        if let Some(mock) = &self.mock {
            mock.set_capturing(capturing);
        }
        self.core.engine.store().set_capturing(capturing);
    }

    pub fn get_rules(&self) {
        let engine = self.core.engine.clone();
        self.spawn(async move { engine.rules().await }, HostResult::Rules);
    }

    pub fn save_rules(
        &self,
        rules: Rules,
        answer: impl FnOnce(Result<ProxyStatus, String>) -> HostResult + Send + 'static,
    ) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                let status = core.save_rules(rules.clone()).await?;
                if let Some(mock) = &mock {
                    mock.set_rules(rules);
                }
                Ok(with_mock_proxy(status, &mock))
            },
            answer,
        );
    }

    /// Reads a mock file as text.
    pub fn read_text_file(&self, path: String) {
        let mock = self.mock.clone();
        let asked = path.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => mock.read_text_file(&path),
                    None => files::read_text_file(path).await,
                }
            },
            move |result| HostResult::TextFile {
                path: asked,
                result,
            },
        );
    }

    /// Writes editor content into the managed mocks folder and answers with its path.
    pub fn write_mock_file(
        &self,
        rule_id: String,
        content: String,
        extension: String,
        answer: impl FnOnce(Result<String, String>) -> HostResult + Send + 'static,
    ) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => Ok(mock.write_mock_file(&rule_id, content, &extension)),
                    None => core.write_mock_file(&rule_id, &content, &extension).await,
                }
            },
            answer,
        );
    }

    /// Where a redirect would send a request for `url`, worked out by the engine with the
    /// code its pipeline uses. The rule need not be saved. Fails when `url` is not a URL.
    pub fn preview_redirect(&self, rule: &RedirectRule, url: &str) {
        self.answer(HostResult::RedirectPreview(redirect::preview(rule, url)));
    }

    /// The pairing token and the devices paired to use exposed ports.
    pub fn get_devices(&self) {
        self.answer(HostResult::Devices(self.core.engine.devices().snapshot()));
    }

    /// Takes a device off the list and answers with the list as it is now.
    pub fn remove_device(&self, ip: &str) {
        self.answer(HostResult::DeviceRemoved(self.core.remove_device(ip)));
    }

    /// Makes a new token, so earlier QR codes stop working. Paired devices stay paired.
    pub fn reset_pairing_token(&self) {
        self.answer(HostResult::Devices(self.core.reset_pairing_token()));
    }

    /// Console output of scripts newer than `after` (a sequence number; 0 for all kept).
    pub fn get_script_logs(&self, after: u64) {
        self.answer(HostResult::ScriptLogs(self.core.engine.script_logs(after)));
    }

    pub fn clear_script_logs(&self) {
        self.core.engine.clear_script_logs();
    }

    /// The Store panel's list: every live key, with the clock it was read at. Quick and
    /// synchronous, as the script logs are.
    pub fn kv_list(&self) {
        let entries = self.core.kv_entries("");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64);
        self.answer(HostResult::KvEntries { entries, now });
    }

    /// An edited value from the panel. Without a time to live the key keeps its own.
    pub fn kv_set(&self, key: String, value: serde_json::Value) {
        let result = self.core.kv_set(&key, value, None);
        self.answer(HostResult::KvSaved { key, result });
    }

    /// The store's change signal brings the list again; nothing else to answer.
    pub fn kv_delete(&self, key: &str) {
        let _ = self.core.kv_delete(key);
    }

    /// Every key goes; the answer counts them for the toast.
    pub fn kv_clear(&self) {
        let count = self.core.kv_entries("").len();
        self.core.kv_clear();
        self.answer(HostResult::KvCleared(count));
    }

    pub fn save_settings(&self, settings: Settings) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        let sent = settings.clone();
        self.spawn_fallible(
            async move {
                let accept = settings.accept_trace_lines;
                let status = core.save_settings(settings).await?;
                // Only once the engine took them, as the mock's own state followed its save.
                if let Some(mock) = &mock {
                    mock.set_accept_trace_lines(accept);
                }
                Ok(with_mock_proxy(status, &mock))
            },
            move |result| HostResult::SettingsSaved {
                settings: sent,
                result,
            },
        );
    }

    pub fn get_ca_info(&self) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn(
            async move {
                match mock {
                    Some(mock) => mock.ca_info(),
                    None => core.ca_info().await,
                }
            },
            HostResult::CaInfo,
        );
    }

    /// Adds the root certificate to the login keychain and marks it trusted (macOS asks
    /// for a password).
    pub fn install_ca_on_mac(&self) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => Ok(mock.install_ca_on_mac()),
                    None => core.install_ca_on_mac().await,
                }
            },
            HostResult::CaInfo,
        );
    }

    pub fn reveal_ca(&self) {
        let core = self.core.clone();
        let mock = self.mock.is_some();
        self.spawn_fallible(
            async move {
                if mock {
                    return Ok(());
                }
                core.reveal_ca().await
            },
            HostResult::CaRevealed,
        );
    }

    pub fn set_system_proxy(&self, enabled: bool) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                match &mock {
                    Some(mock_state) => {
                        mock_state.set_system_proxy(enabled);
                        Ok(with_mock_proxy(core.status().await, &mock))
                    }
                    None => core.set_system_proxy(enabled).await,
                }
            },
            HostResult::SystemProxy,
        );
    }

    pub fn list_android_devices(&self) {
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => Ok(mock.android_devices()),
                    None => reroute_host::system::adb::list_devices().await,
                }
            },
            HostResult::AndroidDevices,
        );
    }

    pub fn set_android_proxy(&self, serial: String, enabled: bool) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        let row = serial.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => {
                        let port = core.engine.settings().await.port;
                        Ok(mock.set_android_proxy(&serial, enabled, port))
                    }
                    None => core.set_android_proxy(&serial, enabled).await,
                }
            },
            move |result| HostResult::AndroidProxySet {
                serial: row,
                result,
            },
        );
    }

    pub fn install_ca_on_android(&self, serial: String) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        let row = serial.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => Ok(mock.install_ca_on_android()),
                    None => core.install_ca_on_android(&serial).await,
                }
            },
            move |result| HostResult::AndroidCaInstalled {
                serial: row,
                result,
            },
        );
    }

    pub fn list_ios_simulators(&self) {
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => Ok(mock.ios_simulators()),
                    None => reroute_host::system::simctl::list_booted().await,
                }
            },
            HostResult::IosSimulators,
        );
    }

    pub fn install_ca_on_ios_simulator(&self, udid: String) {
        let core = self.core.clone();
        let mock = self.mock.is_some();
        self.spawn_fallible(
            async move {
                if mock {
                    return Ok(());
                }
                core.install_ca_on_ios_simulator(&udid).await
            },
            HostResult::IosCaInstalled,
        );
    }

    /// `install cli` and the Connect screen's button (PLAN.md decision 1): links the
    /// running binary to `/usr/local/bin/reroute` (`reroute_host::cli`). Started from
    /// the app's bundle (or from the link itself) that is the bundle's
    /// `Reroute.app/Contents/MacOS/reroute-tui`, since the path is resolved first.
    /// Under `--mock` nothing on the machine changes.
    pub fn install_cli(&self) {
        let mock = self.mock.is_some();
        self.spawn_fallible(
            async move {
                if mock {
                    return Ok(CLI_LINK.to_string());
                }
                tokio::task::spawn_blocking(|| cli::install_cli(&cli::running_exe()?))
                    .await
                    .map_err(|err| err.to_string())?
            },
            HostResult::CliInstalled,
        );
    }

    /// The crate's version, which is the workspace's, is the command's version: the
    /// app's bundle and the release tag carry the same one.
    pub fn get_app_version(&self) -> &'static str {
        if self.mock.is_some() {
            return reroute_logic::mock_traffic::MOCK_VERSION;
        }
        env!("CARGO_PKG_VERSION")
    }

    /// `UpdateModel::load`: the saved update preferences and the running version.
    pub fn load_update_prefs(&self) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        let current_version = self.get_app_version().to_string();
        self.spawn(
            async move {
                match mock {
                    Some(mock) => mock.get_update_prefs(),
                    None => core.update_prefs(),
                }
            },
            move |prefs| HostResult::UpdateLoaded {
                prefs,
                current_version,
            },
        );
    }

    /// Saves the update preferences and answers with them as stored. Does not touch the
    /// proxy.
    pub fn save_update_prefs(&self, prefs: UpdatePrefs) {
        let core = self.core.clone();
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                match mock {
                    Some(mock) => mock.save_update_prefs(prefs),
                    None => core.save_update_prefs(prefs),
                }
            },
            HostResult::UpdatePrefsSaved,
        );
    }

    /// Asks the given endpoint for the latest release. Fails with a readable message.
    /// `automatic` is a check nobody asked for; it travels with the answer.
    pub fn check_for_update(&self, endpoint: String, automatic: bool) {
        let version = self.get_app_version();
        let mock = self.mock.clone();
        let asked = endpoint.clone();
        self.spawn_fallible(
            async move {
                if let Some(mock) = mock {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    return mock.check_for_update(&endpoint);
                }
                update::check(&endpoint, version, update::machine_arch()).await
            },
            move |result| HostResult::UpdateCheck {
                endpoint: asked,
                automatic,
                result,
            },
        );
    }

    /// Downloads the zip into the Downloads folder and answers with the saved file's path.
    pub fn download_update(&self, download: UpdateDownload) {
        let mock = self.mock.clone();
        self.spawn_fallible(
            async move {
                if let Some(mock) = mock {
                    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                    return mock.download_update(&download);
                }
                // Tauri's `download_dir`, with its message when there is none.
                let downloads = dirs::download_dir()
                    .ok_or("Cannot find the Downloads folder: unknown path".to_string())?;
                let saved = update::download(&download, &downloads).await?;
                Ok(saved.to_string_lossy().into_owned())
            },
            HostResult::UpdateDownloaded,
        );
    }

    /// Shows a downloaded zip in Finder.
    pub fn reveal_downloaded_update(&self, path: String) {
        let mock = self.mock.is_some();
        self.spawn_fallible(
            async move {
                // The mock's file is not on disk.
                if mock {
                    return Ok(());
                }
                update::reveal_downloaded_update(&path).await
            },
            HostResult::UpdateRevealed,
        );
    }

    /// `AppModel::load_mcp`.
    pub fn get_mcp_status(&self) {
        let mcp = self.mcp.clone();
        self.spawn(async move { mcp.status().await }, HostResult::McpStatus);
    }

    /// Saves whether agents may connect and starts or stops the endpoint. Does not touch
    /// the proxy.
    pub fn save_mcp_prefs(&self, prefs: McpPrefs) {
        let core = self.core.clone();
        let mcp = self.mcp.clone();
        self.spawn_fallible(
            async move { core.save_mcp_prefs(&mcp, prefs).await },
            HostResult::McpPrefsSaved,
        );
    }
}

/// What the app logs when an answer comes back (`Host::log` calls of `main.rs` and
/// `model/update.rs`): the update settings that would not load, the automatic checks,
/// the MCP endpoint at startup. The screen shows none of it.
pub fn log_answer(result: &HostResult) {
    match result {
        HostResult::UpdateLoaded {
            prefs: Err(error), ..
        } => Host::log(
            "error",
            &format!("Could not load the update settings: {error}"),
        ),
        HostResult::UpdateCheck {
            automatic: true,
            result,
            ..
        } => match result {
            Ok(check) if check.update_available => Host::log(
                "info",
                &format!(
                    "Update check: {} is available (running {})",
                    check.latest_version.as_deref().unwrap_or("null"),
                    check.current_version
                ),
            ),
            Ok(check) => Host::log(
                "info",
                &format!("Update check: {} is up to date", check.current_version),
            ),
            Err(error) => Host::log("error", &format!("Update check failed: {error}")),
        },
        HostResult::McpStatus(Err(error)) => Host::log(
            "error",
            &format!("Could not load the MCP settings: {error}"),
        ),
        HostResult::McpStatus(Ok(mcp)) if mcp.enabled => match &mcp.error {
            Some(error) => Host::log("error", &format!("MCP endpoint is not running: {error}")),
            None => Host::log("info", &format!("MCP endpoint listening at {}", mcp.url)),
        },
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host on a scratch folder whose engine never starts (no port is opened), as the
    /// app's `test_host`.
    fn test_host(
        runtime: &tokio::runtime::Runtime,
        name: &str,
    ) -> (Host, UnboundedReceiver<HostResult>) {
        // A folder per test: the tests run at once and each removes its own.
        let dir =
            std::env::temp_dir().join(format!("reroute-tui-host-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let engine = Engine::new(&dir, files::load_settings(&dir), files::load_rules(&dir))
            .expect("an engine on the scratch folder");
        let core = Core::new(engine, dir);
        let mcp = {
            let _inside_runtime = runtime.enter();
            Arc::new(McpServer::new(core.clone(), Arc::new(|_| {})))
        };
        let (results, rx) = unbounded_channel();
        let host = Host {
            core,
            mcp,
            mock: None,
            runtime: runtime.handle().clone(),
            results,
        };
        (host, rx)
    }

    #[test]
    fn calls_answer_on_the_channel_and_a_panic_is_an_error() {
        let runtime = start_runtime().expect("a runtime");
        let (host, mut results) = test_host(&runtime, "calls");

        host.load();
        let answer = runtime.block_on(results.recv()).expect("an answer");
        let HostResult::Loaded(Ok(loaded)) = answer else {
            panic!("not loaded: {answer:?}");
        };
        assert!(!loaded.status.engine.running);

        host.send(HostRequest::GetRules);
        assert!(matches!(
            runtime.block_on(results.recv()),
            Some(HostResult::Rules(Ok(_)))
        ));

        host.spawn(async { panic!("boom") }, |result: Result<(), String>| {
            HostResult::CaRevealed(result)
        });
        match runtime.block_on(results.recv()) {
            Some(HostResult::CaRevealed(Err(error))) => assert!(error.contains("boom")),
            other => panic!("not an error: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&host.core.data_dir);
    }

    #[test]
    fn the_store_requests_answer_as_the_panel_expects() {
        let runtime = start_runtime().expect("a runtime");
        let (host, mut results) = test_host(&runtime, "store");
        let mut next = || runtime.block_on(results.recv()).expect("an answer");

        host.send(HostRequest::KvSet {
            key: "hits".into(),
            value: serde_json::json!(1),
        });
        assert!(matches!(
            next(),
            HostResult::KvSaved { key, result: Ok(()) } if key == "hits"
        ));
        host.send(HostRequest::KvList);
        let HostResult::KvEntries { entries, now } = next() else {
            panic!("not the entries");
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].value, serde_json::json!(1));
        assert!(now >= entries[0].updated);

        // The store's refusal comes back as the editor shows it.
        host.send(HostRequest::KvSet {
            key: "big".into(),
            value: serde_json::json!("x".repeat(300 * 1024)),
        });
        match next() {
            HostResult::KvSaved {
                key,
                result: Err(error),
            } => assert!(key == "big" && error.contains("256 KB"), "{error}"),
            other => panic!("not refused: {other:?}"),
        }

        // Delete and clear answer nothing: the change signal brings the list.
        host.send(HostRequest::KvDelete("hits".into()));
        host.send(HostRequest::KvSet {
            key: "a".into(),
            value: serde_json::json!(true),
        });
        assert!(matches!(next(), HostResult::KvSaved { key, .. } if key == "a"));
        assert_eq!(host.core.kv_entries("").len(), 1);
        host.send(HostRequest::KvClear);
        host.send(HostRequest::KvList);
        assert!(matches!(next(), HostResult::KvCleared(1)));
        assert!(matches!(next(), HostResult::KvEntries { entries, .. } if entries.is_empty()));
        let _ = std::fs::remove_dir_all(&host.core.data_dir);
    }
}
