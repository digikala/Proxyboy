//! What can happen (ARCHITECTURE.md D4): every arm of the loop's `select!` becomes one
//! `Msg`, and `Model::update` applies it. `HostResult` is the answer side of the app's
//! `bridge.rs`: one variant per `Host` method whose result the model or a screen takes,
//! as plain data. The futures of the app are tokio tasks in `host.rs` (WP2) that send
//! one of these back.

// WP2's loop and host.rs build these; until then only `update` and the tests do.
#![allow(dead_code)]

use reroute_core::flow::{FlowDetail, FlowEvent, SearchScope};
use reroute_core::script::ScriptLogEntry;
use reroute_core::{DeviceList, KvEntry, Rules, Settings};
use reroute_host::mcp::{Change, McpPrefs, McpStatus};
use reroute_host::system::{adb::AndroidDevice, simctl::IosSimulator};
use reroute_host::update::{UpdateCheck, UpdateDownload, UpdatePrefs};
use reroute_host::{CaInfo, ProxyStatus};

/// A host call the model itself asks for while applying a message: what the app's model
/// spawned from inside an update (the rules read back after a failed save, the deep
/// search, the automatic update checks, the download). `update` cannot await, so it
/// pushes these to `Model::requests` and the loop sends each to `host.rs` after the
/// update (WP2).
#[derive(Clone, Debug)]
pub enum HostRequest {
    /// `getRules`.
    GetRules,
    /// `searchFlows`.
    Search {
        query: String,
        scope: SearchScope,
    },
    /// `UpdateModel::load`.
    LoadUpdatePrefs,
    /// `checkForUpdate`, by the `update` command or on the timer.
    UpdateCheck {
        endpoint: String,
        automatic: bool,
    },
    /// `downloadUpdate`.
    DownloadUpdate(UpdateDownload),
    /// `revealDownloadedUpdate`: the saved zip in Finder.
    RevealDownloadedUpdate(String),
    /// `getStatus` (`AppModel::refresh_status`): the networks before the `+1` list opens,
    /// and when the terminal gets the focus back.
    GetStatus,
    /// `clearFlows`: the given flows, or everything.
    ClearFlows(Option<Vec<u64>>),
    /// `setCapturing`; the model has already shown the new state.
    SetCapturing(bool),
    /// `getFlow`: a flow's bodies for a side of Diff.
    GetFlow(u64),
    /// `readTextFile`: a file for a side of Diff.
    ReadTextFile(String),
    /// `saveRules` from a rule screen (WP11) or a command, answered by `RulesSavedTagged`
    /// with the same tag so each tells its own saves apart.
    SaveRulesTagged(Rules, u64),
    /// `writeMockFile`: the editor-managed file of `mock <url>`: the rule's id, the
    /// content and the extension (WP10).
    WriteMockFile(String, String, String),
    /// `writeMockFile` from the Mocks screen before it saves (WP12), answered by
    /// `MockFileWrittenTagged` with the same tag.
    WriteMockFileTagged(String, String, String, u64),
    /// `getMcpStatus` and `saveMcpPrefs`, for `delegate on|off` (WP10).
    GetMcpStatus,
    SaveMcpPrefs(McpPrefs),
    /// `saveSettings`: Skip this host in the sources (WP7), `skip <host>`.
    SaveSettings(Settings),
    /// The Connect screen (WP18): the certificate, the system proxy, adb and simctl,
    /// the update preferences of its settings, and `install cli` (PLAN.md decision 1).
    GetCaInfo,
    InstallCaOnMac,
    RevealCa,
    SetSystemProxy(bool),
    ListAndroidDevices,
    SetAndroidProxy(String, bool),
    InstallCaOnAndroid(String),
    ListIosSimulators,
    InstallCaOnIosSimulator(String),
    SaveUpdatePrefs(UpdatePrefs),
    InstallCli,
    /// `getScriptLogs` and `clearScriptLogs`: the Scripting console (WP14).
    GetScriptLogs(u64),
    ClearScriptLogs,
    /// `previewRedirect`: where the redirect's draft would send a URL (WP13's try-it).
    PreviewRedirect(Box<reroute_core::rules::RedirectRule>, String),
    /// The pair panel (WP15): `removeDevice` and `resetPairingToken`.
    RemoveDevice(String),
    ResetPairingToken,
    /// The Store panel of Scripting: `Core::kv_entries("")`, `kv_set` (no time to live:
    /// a key keeps the deadline it had), `kv_delete` and `kv_clear`.
    KvList,
    KvSet {
        key: String,
        value: serde_json::Value,
    },
    KvDelete(String),
    KvClear,
}

pub enum Msg {
    /// A key, the mouse, a paste, a resize or a focus change of the terminal.
    Term(crossterm::event::Event),
    /// One batch from the host's `Batcher`; the first replays everything captured so far.
    Flows(Vec<FlowEvent>),
    /// The answer to a host call.
    Host(HostResult),
    /// Rules or capture changed by an agent over MCP (`onExternalChange`).
    External(Change),
    /// Every 100 ms: spinners, toast timeouts, the typing pause of the deep search, the
    /// automatic update checks.
    Tick,
}

/// What `AppModel::load` asks for at once (`getStatus`, `getRules`, `getSettings`).
#[derive(Clone, Debug)]
pub struct Loaded {
    pub status: ProxyStatus,
    pub rules: Rules,
    pub settings: Settings,
}

/// The answer to one call of `host.rs`, in the order of the app's `Host` methods. Every
/// fallible call carries the host's message as its `Err`; the model shows it (a toast)
/// or keeps what it had, as the app does.
#[derive(Clone, Debug)]
pub enum HostResult {
    /// `AppModel::load`: the three answers the window waits for before it is usable.
    Loaded(Result<Loaded, String>),
    /// `getStatus` (`AppModel::refresh_status`). A failed refresh leaves the last status.
    Status(Result<ProxyStatus, String>),
    /// `getRules`: the rules read back after a save failed.
    Rules(Result<Rules, String>),
    /// `saveRules` of `SaveRulesTagged`, with its tag (WP11).
    RulesSavedTagged(u64, Result<ProxyStatus, String>),
    /// `saveSettings`: the settings sent, and the status after the save or why it failed.
    SettingsSaved {
        settings: Settings,
        result: Result<ProxyStatus, String>,
    },
    /// `searchFlows`: the ids whose headers or bodies contain the text. The query is sent
    /// back so an answer to a search nobody wants any more is told apart.
    Search {
        query: String,
        scope: SearchScope,
        result: Result<Vec<u64>, String>,
    },
    /// `getFlow`: the detail of one flow, None when it is gone. Boxed: a detail with its
    /// bodies is far larger than any other answer.
    FlowDetail {
        id: u64,
        detail: Option<Box<FlowDetail>>,
    },
    /// `readTextFile`: a mock file as text.
    TextFile {
        path: String,
        result: Result<String, String>,
    },
    /// `writeMockFile`: the path of the managed file.
    MockFileWritten(Result<String, String>),
    /// `writeMockFile` of `WriteMockFileTagged`, with its tag (WP12).
    MockFileWrittenTagged(u64, Result<String, String>),
    /// `previewRedirect`: where the rule would send the URL (the try-it row).
    RedirectPreview(Result<String, String>),
    /// `getDevices`, `resetPairingToken` and the devices watch: the token and the paired
    /// devices.
    Devices(DeviceList),
    /// `removeDevice`: the list as it is now, or why the device stays.
    DeviceRemoved(Result<DeviceList, String>),
    /// `getScriptLogs`: console output newer than what was asked for.
    ScriptLogs(Vec<ScriptLogEntry>),
    /// `getCaInfo` and `installCaOnMac`.
    CaInfo(Result<CaInfo, String>),
    /// `revealCa`.
    CaRevealed(Result<(), String>),
    /// `setSystemProxy`: the status with the switch as it is now.
    SystemProxy(Result<ProxyStatus, String>),
    /// `listAndroidDevices`.
    AndroidDevices(Result<Vec<AndroidDevice>, String>),
    /// `installCaOnAndroid`: where the certificate was put on the device.
    AndroidCaInstalled {
        serial: String,
        result: Result<String, String>,
    },
    /// `setAndroidProxy`: the list after the change, for the row of `serial`.
    AndroidProxySet {
        serial: String,
        result: Result<Vec<AndroidDevice>, String>,
    },
    /// `listIosSimulators`.
    IosSimulators(Result<Vec<IosSimulator>, String>),
    /// `installCaOnIosSimulator`.
    IosCaInstalled(Result<(), String>),
    /// `UpdateModel::load`: the saved preferences and the running version.
    UpdateLoaded {
        prefs: Result<UpdatePrefs, String>,
        current_version: String,
    },
    /// `saveUpdatePrefs`: the preferences as stored, or why they are not usable.
    UpdatePrefsSaved(Result<UpdatePrefs, String>),
    /// `checkForUpdate`: what `endpoint` answered. `automatic` is a check nobody asked
    /// for: its failure goes to the log, never to the screen.
    UpdateCheck {
        endpoint: String,
        automatic: bool,
        result: Result<UpdateCheck, String>,
    },
    /// `downloadUpdate`: where the zip was saved.
    UpdateDownloaded(Result<String, String>),
    /// `revealDownloadedUpdate`.
    UpdateRevealed(Result<(), String>),
    /// `getMcpStatus` (`AppModel::load_mcp`).
    McpStatus(Result<McpStatus, String>),
    /// `saveMcpPrefs`: the status after the endpoint was started or stopped to match, or
    /// why the preferences are not usable.
    McpPrefsSaved(Result<McpStatus, String>),
    /// `install cli`: where the link was made (WP18, PLAN.md decision 1).
    CliInstalled(Result<String, String>),
    /// `KvList`: the store's live entries, sorted by key, and the clock (ms since the
    /// epoch) they were listed at, which the panel's relative times count from.
    KvEntries { entries: Vec<KvEntry>, now: u64 },
    /// `KvSet`: the key written, or why the store refused it.
    KvSaved {
        key: String,
        result: Result<(), String>,
    },
    /// `KvClear`: how many keys went, for the toast the window shows too.
    KvCleared(usize),
    /// The store changed (a script, the panel, an agent): `Core::keep_store_saved`'s
    /// signal, a burst of changes in one.
    KvChanged,
}
