//! Commands the UI calls. Their names and shapes mirror `src/lib/backend.tauri.ts`.
//! The work is done in `proxy_host`, mostly by [`Core`](proxy_host::Core), so the GPUI
//! app runs the same code; a command only unpacks Tauri's arguments.

use crate::state::AppState;
use proxy_core::flow::FlowEvent;
use proxy_core::rules::redirect;
use proxy_core::rules::RedirectRule;
use proxy_core::{DeviceList, FlowDetail, Rules, SearchScope, Settings};
use proxy_host::files;
use proxy_host::mcp::{McpPrefs, McpStatus};
use proxy_host::system::{adb, simctl};
use proxy_host::update::{self, UpdateCheck, UpdateDownload, UpdatePrefs};
use proxy_host::{CaInfo, ProxyStatus};
use std::sync::atomic::Ordering;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

type CommandResult<T> = Result<T, String>;

// ---------------------------------------------------------------- diagnostics

/// Prints a message from the web UI on stderr. Errors inside the webview are otherwise
/// invisible outside its inspector.
#[tauri::command]
pub fn frontend_log(level: String, message: String) {
    let level: String = level.chars().filter(|c| c.is_ascii_alphabetic()).take(8).collect();
    let message: String = message.chars().take(2000).collect();
    eprintln!("[ui:{level}] {message}");
}

// ---------------------------------------------------------------- capture

#[tauri::command]
pub async fn get_status(state: State<'_, AppState>) -> CommandResult<ProxyStatus> {
    Ok(state.core.status().await)
}

/// Streams flow and trace line events into `channel`. The first message replays everything captured so far.
#[tauri::command]
pub fn subscribe_flows(state: State<'_, AppState>, channel: Channel<Vec<FlowEvent>>) -> u64 {
    let id = state.next_subscription.fetch_add(1, Ordering::Relaxed);
    // A sync command runs outside the async runtime; the stream is a task on it.
    let runtime = tauri::async_runtime::handle();
    let task = {
        let _inside_runtime = runtime.inner().enter();
        // The window was closed or reloaded when sending fails; a new page subscribes again.
        state.core.subscribe_flows(move |batch| channel.send(batch).is_ok())
    };
    state.subscriptions.lock().unwrap().insert(id, task);
    id
}

#[tauri::command]
pub fn unsubscribe_flows(state: State<'_, AppState>, subscription_id: u64) {
    if let Some(task) = state.subscriptions.lock().unwrap().remove(&subscription_id) {
        task.abort();
    }
}

#[tauri::command]
pub fn get_flow(state: State<'_, AppState>, id: u64) -> Option<FlowDetail> {
    state.core.engine.store().detail(id)
}

/// Full-text search over captured traffic; returns the ids of matching flows.
#[tauri::command]
pub async fn search_flows(state: State<'_, AppState>, query: String, scope: SearchScope) -> CommandResult<Vec<u64>> {
    state.core.search_flows(query, scope).await
}

#[tauri::command]
pub fn clear_flows(state: State<'_, AppState>, ids: Option<Vec<u64>>) {
    state.core.engine.store().clear(ids);
}

#[tauri::command]
pub fn set_capturing(state: State<'_, AppState>, capturing: bool) {
    state.core.engine.store().set_capturing(capturing);
}

// ---------------------------------------------------------------- rules

#[tauri::command]
pub async fn get_rules(state: State<'_, AppState>) -> CommandResult<Rules> {
    Ok(state.core.engine.rules().await)
}

#[tauri::command]
pub async fn save_rules(state: State<'_, AppState>, rules: Rules) -> CommandResult<ProxyStatus> {
    state.core.save_rules(rules).await
}

/// Where a redirect would send a request for `url` under `rule`, which need not be saved.
#[tauri::command]
pub fn preview_redirect(rule: RedirectRule, url: String) -> CommandResult<String> {
    redirect::preview(&rule, &url)
}

#[tauri::command]
pub async fn read_text_file(path: String) -> CommandResult<String> {
    files::read_text_file(path).await
}

/// Saves editor content for a mock and returns the file's path.
#[tauri::command]
pub async fn write_mock_file(state: State<'_, AppState>, rule_id: String, content: String, extension: String) -> CommandResult<String> {
    state.core.write_mock_file(&rule_id, &content, &extension).await
}

// ---------------------------------------------------------------- paired devices

/// The pairing token (it goes into the QR code) and the devices paired so far.
#[tauri::command]
pub fn get_devices(state: State<'_, AppState>) -> DeviceList {
    state.core.engine.devices().snapshot()
}

/// Takes a device off the list; its next request to a paired-only port gets 403.
#[tauri::command]
pub fn remove_device(state: State<'_, AppState>, ip: String) -> CommandResult<DeviceList> {
    state.core.remove_device(&ip)
}

/// Makes a new token, so a QR code shown or photographed earlier stops working.
/// Devices that are already paired stay paired.
#[tauri::command]
pub fn reset_pairing_token(state: State<'_, AppState>) -> DeviceList {
    state.core.reset_pairing_token()
}

// ---------------------------------------------------------------- scripts

/// Console output of scripts newer than `after` (a sequence number; 0 for everything kept).
#[tauri::command]
pub fn get_script_logs(state: State<'_, AppState>, after: u64) -> Vec<proxy_core::script::ScriptLogEntry> {
    state.core.engine.script_logs(after)
}

#[tauri::command]
pub fn clear_script_logs(state: State<'_, AppState>) {
    state.core.engine.clear_script_logs();
}

// ---------------------------------------------------------------- settings

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<Settings> {
    Ok(state.core.engine.settings().await)
}

#[tauri::command]
pub async fn save_settings(state: State<'_, AppState>, settings: Settings) -> CommandResult<ProxyStatus> {
    state.core.save_settings(settings).await
}

// ---------------------------------------------------------------- this Mac

#[tauri::command]
pub async fn get_ca_info(state: State<'_, AppState>) -> CommandResult<CaInfo> {
    Ok(state.core.ca_info().await)
}

#[tauri::command]
pub async fn install_ca_on_mac(state: State<'_, AppState>) -> CommandResult<CaInfo> {
    state.core.install_ca_on_mac().await
}

#[tauri::command]
pub async fn reveal_ca(state: State<'_, AppState>) -> CommandResult<()> {
    state.core.reveal_ca().await
}

#[tauri::command]
pub async fn set_system_proxy(state: State<'_, AppState>, enabled: bool) -> CommandResult<ProxyStatus> {
    state.core.set_system_proxy(enabled).await
}

// ---------------------------------------------------------------- Android

#[tauri::command]
pub async fn list_android_devices() -> CommandResult<Vec<adb::AndroidDevice>> {
    adb::list_devices().await
}

#[tauri::command]
pub async fn set_android_proxy(state: State<'_, AppState>, serial: String, enabled: bool) -> CommandResult<Vec<adb::AndroidDevice>> {
    state.core.set_android_proxy(&serial, enabled).await
}

#[tauri::command]
pub async fn install_ca_on_android(state: State<'_, AppState>, serial: String) -> CommandResult<String> {
    state.core.install_ca_on_android(&serial).await
}

// ---------------------------------------------------------------- iOS

#[tauri::command]
pub async fn list_ios_simulators() -> CommandResult<Vec<simctl::IosSimulator>> {
    simctl::list_booted().await
}

#[tauri::command]
pub async fn install_ca_on_ios_simulator(state: State<'_, AppState>, udid: String) -> CommandResult<()> {
    state.core.install_ca_on_ios_simulator(&udid).await
}

// ---------------------------------------------------------------- updates

#[tauri::command]
pub fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub fn get_update_prefs(state: State<'_, AppState>) -> UpdatePrefs {
    state.core.update_prefs()
}

/// Saves the update preferences and returns them as stored. The proxy is not involved.
#[tauri::command]
pub fn save_update_prefs(state: State<'_, AppState>, prefs: UpdatePrefs) -> CommandResult<UpdatePrefs> {
    state.core.save_update_prefs(prefs)
}

/// Asks `endpoint` (not necessarily the saved one: Settings checks what is typed) for the
/// latest release and compares it with this app.
#[tauri::command]
pub async fn check_for_update(app: AppHandle, endpoint: String) -> CommandResult<UpdateCheck> {
    update::check(&endpoint, &app.package_info().version.to_string(), update::machine_arch()).await
}

/// Downloads a release zip into the Downloads folder and returns its path.
#[tauri::command]
pub async fn download_update(app: AppHandle, download: UpdateDownload) -> CommandResult<String> {
    let downloads = app.path().download_dir().map_err(|err| format!("Cannot find the Downloads folder: {err}"))?;
    let saved = update::download(&download, &downloads).await?;
    Ok(saved.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn reveal_downloaded_update(path: String) -> CommandResult<()> {
    update::reveal_downloaded_update(&path).await
}

// ---------------------------------------------------------------- AI agents (MCP)

#[tauri::command]
pub async fn get_mcp_status(state: State<'_, AppState>) -> CommandResult<McpStatus> {
    Ok(state.mcp.status().await)
}

/// Saves whether agents may connect and on which port, and starts or stops the endpoint
/// to match. The proxy is not involved.
#[tauri::command]
pub async fn save_mcp_prefs(state: State<'_, AppState>, prefs: McpPrefs) -> CommandResult<McpStatus> {
    state.core.save_mcp_prefs(&state.mcp, prefs).await
}
