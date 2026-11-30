//! Tokio and gpui side by side. Ported from `src/lib/backend.ts` (the `Backend`
//! interface: every operation the window asks of the host, with its doc comment),
//! `src/lib/backend.tauri.ts`, `src-tauri/src/commands.rs` (how each operation calls
//! `Core`) and the wiring of `src-tauri/src/lib.rs` (startup, external changes, the
//! system proxy restored on exit).
//!
//! The engine, the MCP endpoint, the update check and the system integrations are tokio
//! code; gpui has its own executor. `run` puts a future on tokio and hands back a future
//! any executor can await, so a view does
//!
//! ```ignore
//! let status = bridge::host(cx).get_status();
//! cx.spawn(async move |this, cx| {
//!     let Ok(status) = status.await else { return };
//!     this.update(cx, |model, cx| { model.status = Some(status); cx.notify(); })
//! }).detach();
//! ```
//!
//! and never blocks the UI thread on the engine.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use futures::channel::oneshot;
use gpui::{App, Entity, Global, PathPromptOptions};
use reroute_core::flow::FlowEvent;
use reroute_core::rules::{redirect, RedirectRule};
use reroute_core::script::ScriptLogEntry;
use reroute_core::{DeviceList, Engine, FlowDetail, KvEntry, Rules, SearchScope, Settings};
use reroute_host::cli;
use reroute_host::files;
use reroute_host::mcp::{Change, McpPrefs, McpServer, McpStatus, Notify};
use reroute_host::system::{adb, simctl, system_proxy};
use reroute_host::update::{self, UpdateCheck, UpdateDownload, UpdatePrefs};
use reroute_host::{CaInfo, Core, ProxyStatus};

use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use reroute_logic::mock_traffic::Mock;

/// The name of the runtime's threads: a panic there is caught by tokio (`run`), which
/// `crash` tells apart from one that ends the app.
pub const ENGINE_THREAD: &str = "reroute-engine";

/// Set once in main before the gpui app starts.
static RUNTIME: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// Builds the multi-thread runtime the engine runs on and makes it `runtime()`. The
/// caller keeps the returned value alive until the app ends.
pub fn start_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name(ENGINE_THREAD)
        .build()?;
    RUNTIME
        .set(runtime.handle().clone())
        .expect("the runtime is started once");
    Ok(runtime)
}

pub fn runtime() -> &'static tokio::runtime::Handle {
    RUNTIME
        .get()
        .expect("bridge::start_runtime runs before anything uses the engine")
}

/// Runs an engine future on tokio; the returned future is executor-agnostic and is
/// awaited inside `cx.spawn`. An engine future that panics comes back as an error, the
/// way a failed command rejects in the web UI, instead of taking the window down.
pub fn run<F>(fut: F) -> impl Future<Output = Result<F::Output, String>> + 'static
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    // A test with a whole window runs the engine on its own thread: gpui's test
    // scheduler allows no other.
    #[cfg(test)]
    if INLINE.get() {
        let out = TEST_RUNTIME.with(|runtime| runtime.block_on(fut));
        return futures::future::Either::Left(std::future::ready(Ok(out)));
    }
    let (tx, rx) = oneshot::channel();
    let task = runtime().spawn(fut);
    runtime().spawn(async move {
        // Nobody waits any more when the view that asked is gone; that is fine.
        let _ = tx.send(task.await.map_err(|err| err.to_string()));
    });
    let done = async move {
        rx.await
            .unwrap_or_else(|_| Err("the engine stopped".to_string()))
    };
    #[cfg(test)]
    return futures::future::Either::Right(done);
    #[cfg(not(test))]
    done
}

#[cfg(test)]
thread_local! {
    /// Set by `test_host` for the test's thread.
    static INLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TEST_RUNTIME: tokio::runtime::Runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime for tests");
}

/// `run` for an operation that fails on its own: one error for both ways of failing.
fn run_fallible<F, T>(fut: F) -> impl Future<Output = Result<T, String>> + 'static
where
    F: Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
{
    let done = run(fut);
    async move { done.await? }
}

/// Where the app keeps its files (`~/Library/Application Support/Reroute` on macOS,
/// `%APPDATA%\Reroute` on Windows), shared with the `reroute` command. The host moves
/// the folder of an earlier version to this name once.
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

/// The engine and the MCP endpoint, as a gpui global.
pub struct Host {
    pub core: Core,
    pub mcp: Arc<McpServer>,
    /// `--mock`: generated traffic and a pretend update server in place of the engine's
    /// flows and the real update check (see `mock_traffic`). Everything else stays real.
    pub mock: Option<Arc<Mock>>,
}

impl Global for Host {}

pub fn host(cx: &App) -> &Host {
    cx.global::<Host>()
}

/// What an agent changed, and devices that paired: fed by the `Notify` callback and the
/// devices watch on tokio threads, read by `ExternalChanges::attach` on gpui.
pub struct ExternalChanges {
    changes: async_channel::Receiver<Change>,
    devices: async_channel::Receiver<DeviceList>,
    /// One message per change of the script store.
    store: async_channel::Receiver<()>,
}

/// `setup` of `src-tauri/src/lib.rs`, before the window opens: puts back a system proxy
/// left by a run that ended without cleanup, starts the engine and the MCP endpoint, and
/// follows the paired devices. A busy port is not fatal: the window opens and shows the
/// error. Only a data folder that cannot be used, or a root certificate that cannot be
/// made, stops the app.
pub fn start_host(
    data_dir: &Path,
    mock: Option<Arc<Mock>>,
) -> Result<(Host, ExternalChanges), String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|err| format!("Cannot create {}: {err}", data_dir.display()))?;

    // If the last run ended without cleanup, the machine still points at a dead proxy.
    let backup = files::system_proxy_backup(data_dir);
    // Under --mock nothing leaves the app, so there is nothing of ours to put back.
    if mock.is_none() && system_proxy::is_enabled(&backup) {
        if let Err(err) = system_proxy::disable(&backup) {
            eprintln!("could not restore the system proxy settings: {err}");
        }
    }

    let engine = Engine::new(
        data_dir,
        files::load_settings(data_dir),
        files::load_rules(data_dir),
    )
    .map_err(|err| err.to_string())?;
    // Before any port opens, so a paired device is never turned away at startup.
    engine.devices().restore(files::load_devices(data_dir));
    runtime().block_on(engine.start());

    let core = Core::new(engine, data_dir.to_path_buf());
    // reroute_host spawns its tasks with tokio, so the watch starts inside the runtime.
    let (devices_tx, devices) = async_channel::unbounded();
    {
        let _inside_runtime = runtime().enter();
        core.keep_devices_saved(move |list| {
            // Closed only when the app is quitting.
            let _ = devices_tx.try_send(list.clone());
        });
    }
    // Scripts write to the store inside the engine; the panel follows its signal, and
    // the file is saved after changes as the other files are.
    let (store_tx, store) = async_channel::unbounded();
    {
        let _inside_runtime = runtime().enter();
        core.keep_store_saved(move || {
            let _ = store_tx.try_send(());
        });
    }
    // The window only learns about its own changes from the operations it calls; what
    // an agent changes has to be pushed to it.
    let (changes_tx, changes) = async_channel::unbounded();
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
        let _ = changes_tx.try_send(change);
    });
    let mcp = Arc::new(McpServer::new(core.clone(), notify));
    // Like the proxy's port, a busy one is shown in Settings instead of being fatal.
    runtime().block_on(mcp.apply(files::load_mcp_prefs(&core.data_dir)));

    Ok((
        Host { core, mcp, mock },
        ExternalChanges {
            changes,
            devices,
            store,
        },
    ))
}

/// A host for tests that show a whole window: the engine on a scratch folder, never
/// started (no port is opened), with `mock` answering for flows and everything that
/// would touch the machine, as under `--mock`.
#[cfg(test)]
pub fn test_host(mock: Arc<Mock>) -> Host {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static MADE: AtomicUsize = AtomicUsize::new(0);
    INLINE.set(true);
    let dir = std::env::temp_dir().join(format!(
        "reroute-test-{}-{}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let engine = Engine::new(&dir, files::load_settings(&dir), files::load_rules(&dir))
        .expect("an engine on the scratch folder");
    let core = Core::new(engine, dir);
    let notify: Notify = Arc::new(|_| {});
    let mcp = TEST_RUNTIME.with(|runtime| {
        let _inside_runtime = runtime.enter();
        Arc::new(McpServer::new(core.clone(), notify))
    });
    Host {
        core,
        mcp,
        mock: Some(mock),
    }
}

impl ExternalChanges {
    /// Applies what arrives to the entities for the rest of the run (`onExternalChange`
    /// of app.ts: rules and status, capture, the device list).
    pub fn attach(self, app: Entity<AppModel>, devices: Entity<Devices>, cx: &mut App) {
        let Self {
            changes,
            devices: device_lists,
            store,
        } = self;
        let store_changes = crate::model::store::init(cx);
        cx.spawn(async move |cx| {
            while let Ok(()) = store.recv().await {
                // A script writing on every request sends many; one repaint takes them all.
                while store.try_recv().is_ok() {}
                store_changes.update(cx, |changes, cx| changes.changed(cx));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Ok(change) = changes.recv().await {
                app.update(cx, |app, cx| app.apply_change(change, cx));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Ok(list) = device_lists.recv().await {
                devices.update(cx, |devices, cx| devices.set_list(list, cx));
            }
        })
        .detach();
    }
}

/// Streams flow and trace line events into `flows` for the rest of the run. The first
/// batch replays everything captured so far; after a lag the whole state is sent again.
/// `Core::subscribe_flows` batches over `BATCH_WINDOW` on tokio, so the UI side applies
/// each batch as it comes (flows.ts's second 50 ms timer existed for IPC). Nobody else
/// subscribes to the store.
pub fn start_flow_stream(flows: Entity<Flows>, cx: &mut App) {
    // The mock's events come down its own channel; its first batch is the replay.
    if let Some(mock) = host(cx).mock.clone() {
        let rx = mock.events();
        {
            let _inside_runtime = runtime().enter();
            mock.start_live(runtime());
        }
        cx.spawn(async move |cx| {
            while let Ok(mut events) = rx.recv().await {
                while let Ok(more) = rx.try_recv() {
                    events.extend(more);
                }
                flows.update(cx, |flows, cx| {
                    flows.apply(events);
                    cx.notify();
                });
            }
        })
        .detach();
        return;
    }
    // Unbounded: the batching already bounds the rate, and a bounded channel would stall
    // the engine's task while the UI is busy.
    let (tx, rx) = async_channel::unbounded::<Vec<FlowEvent>>();
    {
        let _inside_runtime = runtime().enter();
        // Sending fails once the app is quitting; the stream then ends.
        host(cx)
            .core
            .subscribe_flows(move |batch| tx.try_send(batch).is_ok());
    }
    cx.spawn(async move |cx| {
        while let Ok(mut events) = rx.recv().await {
            // Whatever queued up while the UI was busy goes in the same update.
            while let Ok(more) = rx.try_recv() {
                events.extend(more);
            }
            flows.update(cx, |flows, cx| {
                flows.apply(events);
                cx.notify();
            });
        }
    })
    .detach();
}

/// `RunEvent::Exit` of lib.rs: leave the machine's network settings the way we found
/// them, and put the script store's last changes on disk. Registered once, in main.
pub fn restore_system_proxy_on_quit(cx: &mut App) {
    cx.on_app_quit(|cx| {
        // The mock never changed the machine's settings, so there is nothing to restore.
        // A change within the last second may not be on disk yet.
        if let Err(err) = host(cx).core.save_store() {
            eprintln!("could not save the script store: {err}");
        }
        if host(cx).mock.is_none() {
            let backup = host(cx).core.system_proxy_backup();
            if let Err(err) = system_proxy::disable(&backup) {
                eprintln!("could not restore the system proxy settings: {err}");
            }
        }
        async {}
    })
    .detach();
}

/// The rest of the `Backend` interface of backend.ts. `setWindowTheme` is
/// `theme::apply`, and `setMenuState`/`onMenu` are the menu bar (WP7); `subscribeFlows`
/// and `onExternalChange` are `start_flow_stream` and `ExternalChanges` above.
// The views of later packages call these.
#[allow(dead_code)]
impl Host {
    /// Sends a diagnostic line to the host's log (the terminal in development). Trimmed
    /// as `frontend_log` in commands.rs trims what the web UI sends.
    pub fn log(level: &str, message: &str) {
        let level: String = level
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .take(8)
            .collect();
        let message: String = message.chars().take(2000).collect();
        eprintln!("[ui:{level}] {message}");
    }

    pub fn get_status(&self) -> impl Future<Output = Result<ProxyStatus, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run(async move { with_mock_proxy(core.status().await, &mock) })
    }

    pub fn get_flow(&self, id: u64) -> Option<FlowDetail> {
        if let Some(mock) = &self.mock {
            return mock.get_flow(id);
        }
        self.core.engine.store().detail(id)
    }

    /// Ids of flows whose headers or (decoded) bodies contain the text, case-insensitively.
    pub fn search_flows(
        &self,
        query: String,
        scope: SearchScope,
    ) -> impl Future<Output = Result<Vec<u64>, String>> + 'static {
        if let Some(mock) = self.mock.clone() {
            return futures::future::Either::Left(std::future::ready(Ok(
                mock.search(&query, scope)
            )));
        }
        let core = self.core.clone();
        futures::future::Either::Right(run_fallible(async move {
            core.search_flows(query, scope).await
        }))
    }

    /// Removes the given flows, or everything when ids is omitted.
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

    pub fn get_rules(&self) -> impl Future<Output = Result<Rules, String>> + 'static {
        let engine = self.core.engine.clone();
        run(async move { engine.rules().await })
    }

    pub fn save_rules(
        &self,
        rules: Rules,
    ) -> impl Future<Output = Result<ProxyStatus, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            let status = core.save_rules(rules.clone()).await?;
            if let Some(mock) = &mock {
                mock.set_rules(rules);
            }
            Ok(with_mock_proxy(status, &mock))
        })
    }

    /// Reads a mock file as text.
    pub fn read_text_file(
        &self,
        path: String,
    ) -> impl Future<Output = Result<String, String>> + 'static {
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => mock.read_text_file(&path),
                None => files::read_text_file(path).await,
            }
        })
    }

    /// One file chosen in the system's open panel, or None when it was cancelled.
    pub fn pick_file(cx: &App) -> impl Future<Output = Result<Option<String>, String>> + 'static {
        Self::pick(cx, false)
    }

    /// One folder chosen in the system's open panel, or None when it was cancelled.
    pub fn pick_directory(
        cx: &App,
    ) -> impl Future<Output = Result<Option<String>, String>> + 'static {
        Self::pick(cx, true)
    }

    /// backend.tauri.ts: `open({ multiple: false, directory })`.
    fn pick(
        cx: &App,
        directory: bool,
    ) -> impl Future<Output = Result<Option<String>, String>> + 'static {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: !directory,
            directories: directory,
            multiple: false,
            prompt: None,
        });
        async move {
            let paths = picked
                .await
                .map_err(|_| "The file dialog closed unexpectedly".to_string())?
                .map_err(|err| err.to_string())?;
            Ok(paths
                .and_then(|paths| paths.into_iter().next())
                .map(|path| path.to_string_lossy().into_owned()))
        }
    }

    /// Writes editor content into the managed mocks folder and returns its path.
    pub fn write_mock_file(
        &self,
        rule_id: String,
        content: String,
        extension: String,
    ) -> impl Future<Output = Result<String, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => Ok(mock.write_mock_file(&rule_id, content, &extension)),
                None => core.write_mock_file(&rule_id, &content, &extension).await,
            }
        })
    }

    /// Where a redirect would send a request for `url`, worked out by the engine with the
    /// code its pipeline uses. The rule need not be saved. Fails when `url` is not a URL.
    pub fn preview_redirect(&self, rule: &RedirectRule, url: &str) -> Result<String, String> {
        redirect::preview(rule, url)
    }

    /// The pairing token and the devices paired to use exposed ports.
    pub fn get_devices(&self) -> DeviceList {
        self.core.engine.devices().snapshot()
    }

    /// Takes a device off the list and returns the list as it is now.
    pub fn remove_device(&self, ip: &str) -> Result<DeviceList, String> {
        self.core.remove_device(ip)
    }

    /// Makes a new token, so earlier QR codes stop working. Paired devices stay paired.
    pub fn reset_pairing_token(&self) -> DeviceList {
        self.core.reset_pairing_token()
    }

    /// Console output of scripts newer than `after` (a sequence number; 0 for all that is kept).
    pub fn get_script_logs(&self, after: u64) -> Vec<ScriptLogEntry> {
        self.core.engine.script_logs(after)
    }

    /// The script store's live entries, sorted by key.
    pub fn kv_entries(&self) -> Vec<KvEntry> {
        self.core.kv_entries("")
    }

    /// Whether the store holds a live value under `key`.
    pub fn kv_has(&self, key: &str) -> bool {
        self.core.engine.kv().get(key).is_some()
    }

    /// How many keys the store holds.
    pub fn kv_len(&self) -> usize {
        self.core.engine.kv().len()
    }

    /// Puts a value under a key, keeping the deadline the key had.
    pub fn kv_set(&self, key: &str, value: serde_json::Value) -> Result<(), String> {
        self.core.kv_set(key, value, None)
    }

    pub fn kv_delete(&self, key: &str) -> bool {
        self.core.kv_delete(key)
    }

    pub fn kv_clear(&self) {
        self.core.kv_clear()
    }

    pub fn clear_script_logs(&self) {
        self.core.engine.clear_script_logs();
    }

    pub fn get_settings(&self) -> impl Future<Output = Result<Settings, String>> + 'static {
        let engine = self.core.engine.clone();
        run(async move { engine.settings().await })
    }

    pub fn save_settings(
        &self,
        settings: Settings,
    ) -> impl Future<Output = Result<ProxyStatus, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            let accept = settings.accept_trace_lines;
            let status = core.save_settings(settings).await?;
            // Only once the engine took them, as the mock's own state followed its save.
            if let Some(mock) = &mock {
                mock.set_accept_trace_lines(accept);
            }
            Ok(with_mock_proxy(status, &mock))
        })
    }

    pub fn get_ca_info(&self) -> impl Future<Output = Result<CaInfo, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run(async move {
            match mock {
                Some(mock) => mock.ca_info(),
                None => core.ca_info().await,
            }
        })
    }

    /// Adds the root certificate to the login keychain and marks it trusted (macOS asks for a password).
    pub fn install_ca_on_mac(&self) -> impl Future<Output = Result<CaInfo, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => Ok(mock.install_ca_on_mac()),
                None => core.install_ca_on_mac().await,
            }
        })
    }

    pub fn reveal_ca(&self) -> impl Future<Output = Result<(), String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.is_some();
        run_fallible(async move {
            if mock {
                return Ok(());
            }
            core.reveal_ca().await
        })
    }

    pub fn set_system_proxy(
        &self,
        enabled: bool,
    ) -> impl Future<Output = Result<ProxyStatus, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            match &mock {
                Some(mock_state) => {
                    mock_state.set_system_proxy(enabled);
                    Ok(with_mock_proxy(core.status().await, &mock))
                }
                None => core.set_system_proxy(enabled).await,
            }
        })
    }

    pub fn list_android_devices(
        &self,
    ) -> impl Future<Output = Result<Vec<adb::AndroidDevice>, String>> + 'static {
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => Ok(mock.android_devices()),
                None => adb::list_devices().await,
            }
        })
    }

    pub fn set_android_proxy(
        &self,
        serial: String,
        enabled: bool,
    ) -> impl Future<Output = Result<Vec<adb::AndroidDevice>, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => {
                    let port = core.engine.settings().await.port;
                    Ok(mock.set_android_proxy(&serial, enabled, port))
                }
                None => core.set_android_proxy(&serial, enabled).await,
            }
        })
    }

    pub fn install_ca_on_android(
        &self,
        serial: String,
    ) -> impl Future<Output = Result<String, String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => Ok(mock.install_ca_on_android()),
                None => core.install_ca_on_android(&serial).await,
            }
        })
    }

    pub fn list_ios_simulators(
        &self,
    ) -> impl Future<Output = Result<Vec<simctl::IosSimulator>, String>> + 'static {
        let mock = self.mock.clone();
        run_fallible(async move {
            match mock {
                Some(mock) => Ok(mock.ios_simulators()),
                None => simctl::list_booted().await,
            }
        })
    }

    pub fn install_ca_on_ios_simulator(
        &self,
        udid: String,
    ) -> impl Future<Output = Result<(), String>> + 'static {
        let core = self.core.clone();
        let mock = self.mock.is_some();
        run_fallible(async move {
            if mock {
                return Ok(());
            }
            core.install_ca_on_ios_simulator(&udid).await
        })
    }

    /// `install cli` and the Connect screen's "Install the reroute command": links
    /// `/usr/local/bin/reroute` to the terminal UI beside this binary
    /// (`Reroute.app/Contents/MacOS/reroute-tui`), off the UI thread. Answers with the
    /// link's path. Under `--mock` nothing on the machine changes.
    pub fn install_cli(&self) -> impl Future<Output = Result<String, String>> + 'static {
        let mock = self.mock.is_some();
        run_fallible(async move {
            if mock {
                return Ok(cli::CLI_LINK.to_string());
            }
            tokio::task::spawn_blocking(|| cli::install_cli(&cli_target(&cli::running_exe()?)?))
                .await
                .map_err(|err| err.to_string())?
        })
    }

    /// The crate's version, which is the workspace's, is the app's version: the bundle's
    /// Info.plist and the release tag are checked against it too.
    pub fn get_app_version(&self) -> &'static str {
        if self.mock.is_some() {
            return reroute_logic::mock_traffic::MOCK_VERSION;
        }
        env!("CARGO_PKG_VERSION")
    }

    pub fn get_update_prefs(&self) -> UpdatePrefs {
        if let Some(mock) = &self.mock {
            return mock.get_update_prefs();
        }
        self.core.update_prefs()
    }

    /// Saves the update preferences and returns them as stored. Does not touch the proxy.
    pub fn save_update_prefs(&self, prefs: UpdatePrefs) -> Result<UpdatePrefs, String> {
        if let Some(mock) = &self.mock {
            return mock.save_update_prefs(prefs);
        }
        self.core.save_update_prefs(prefs)
    }

    /// Asks the given endpoint for the latest release. Fails with a readable message.
    pub fn check_for_update(
        &self,
        endpoint: String,
    ) -> impl Future<Output = Result<UpdateCheck, String>> + 'static {
        let version = self.get_app_version();
        let mock = self.mock.clone();
        run_fallible(async move {
            if let Some(mock) = mock {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                return mock.check_for_update(&endpoint);
            }
            update::check(&endpoint, version, update::machine_arch()).await
        })
    }

    /// Downloads the zip into the Downloads folder and returns the path of the saved file.
    pub fn download_update(
        &self,
        download: UpdateDownload,
    ) -> impl Future<Output = Result<String, String>> + 'static {
        let mock = self.mock.clone();
        run_fallible(async move {
            if let Some(mock) = mock {
                tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                return mock.download_update(&download);
            }
            // Tauri's `download_dir`, with its message when there is none.
            let downloads = dirs::download_dir()
                .ok_or("Cannot find the Downloads folder: unknown path".to_string())?;
            let saved = update::download(&download, &downloads).await?;
            Ok(saved.to_string_lossy().into_owned())
        })
    }

    /// Shows a downloaded zip in Finder.
    pub fn reveal_downloaded_update(
        &self,
        path: String,
    ) -> impl Future<Output = Result<(), String>> + 'static {
        let mock = self.mock.is_some();
        run_fallible(async move {
            // The mock's file is not on disk.
            if mock {
                return Ok(());
            }
            update::reveal_downloaded_update(&path).await
        })
    }

    pub fn get_mcp_status(&self) -> impl Future<Output = Result<McpStatus, String>> + 'static {
        let mcp = self.mcp.clone();
        run(async move { mcp.status().await })
    }

    /// Saves whether agents may connect and starts or stops the endpoint. Does not touch the proxy.
    pub fn save_mcp_prefs(
        &self,
        prefs: McpPrefs,
    ) -> impl Future<Output = Result<McpStatus, String>> + 'static {
        let core = self.core.clone();
        let mcp = self.mcp.clone();
        run_fallible(async move { core.save_mcp_prefs(&mcp, prefs).await })
    }
}

/// The terminal UI beside `exe`, which `install cli` links. A build without it (cargo
/// builds it only when asked) is refused rather than linked to nothing.
fn cli_target(exe: &Path) -> Result<PathBuf, String> {
    let target = cli::cli_beside(exe);
    if target.is_file() {
        Ok(target)
    } else {
        Err(format!("{} does not exist", target.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_future_that_panics_comes_back_as_an_error() {
        // Kept alive for the test; the only test that starts the runtime.
        let _runtime = start_runtime().unwrap();
        let answered = futures::executor::block_on(run(async { 7 }));
        assert_eq!(answered, Ok(7));
        let failed = futures::executor::block_on(run_fallible(async {
            Err::<(), _>("refused".to_string())
        }));
        assert_eq!(failed, Err("refused".to_string()));
        let panicked: Result<(), String> =
            futures::executor::block_on(run(async { panic!("boom") }));
        assert!(panicked.unwrap_err().contains("boom"));
    }

    #[test]
    fn install_cli_links_only_a_terminal_ui_that_is_there() {
        let dir = std::env::temp_dir().join(format!("reroute-app-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let exe = dir.join("Reroute");
        assert_eq!(
            cli_target(&exe),
            Err(format!(
                "{} does not exist",
                dir.join(cli::CLI_BIN).display()
            ))
        );
        std::fs::write(dir.join(cli::CLI_BIN), "").unwrap();
        assert_eq!(cli_target(&exe), Ok(dir.join(cli::CLI_BIN)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_cli_under_the_mock_changes_nothing_and_names_the_link() {
        use reroute_logic::mock_traffic::MockOptions;
        let mock = Mock::new(
            MockOptions {
                quiet: true,
                ..MockOptions::default()
            },
            1_700_000_000_000,
        );
        let host = test_host(Arc::new(mock));
        let answered = futures::executor::block_on(host.install_cli());
        assert_eq!(answered, Ok("/usr/local/bin/reroute".to_string()));
    }
}
