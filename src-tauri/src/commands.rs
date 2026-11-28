//! Commands the UI calls. Their names and shapes mirror `src/lib/backend.tauri.ts`.

use crate::mcp::{McpPrefs, McpStatus};
use crate::state::{load_update_prefs, save_json, AppState, ProxyStatus};
use crate::stream::Batcher;
use crate::system::{adb, keychain, macos_proxy, run, simctl};
use crate::update::{self, UpdateCheck, UpdateDownload, UpdatePrefs};
use proxy_core::flow::FlowEvent;
use proxy_core::rules::redirect;
use proxy_core::rules::RedirectRule;
use proxy_core::{DeviceList, FlowDetail, Rules, SearchScope, Settings};
use serde::Serialize;
use std::ffi::OsStr;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tokio::sync::broadcast::error::RecvError;

/// How long flow events are collected before being sent to the UI as one message.
const BATCH_WINDOW: Duration = Duration::from_millis(50);
const MAX_TEXT_FILE: u64 = 20 * 1024 * 1024;

type CommandResult<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaInfo {
    cert_path: String,
    fingerprint: String,
    not_after: String,
    common_name: String,
    trusted_on_mac: bool,
}

async fn ca_info(state: &AppState) -> CaInfo {
    let ca = state.core.engine.ca();
    CaInfo {
        cert_path: ca.cert_path.to_string_lossy().into_owned(),
        fingerprint: ca.fingerprint.clone(),
        not_after: ca.not_after.clone(),
        common_name: ca.common_name.clone(),
        trusted_on_mac: keychain::is_trusted(&ca.cert_path).await,
    }
}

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

/// Everything captured so far, as the events that rebuild it in an empty list.
fn replay(store: &proxy_core::store::FlowStore) -> Vec<FlowEvent> {
    vec![FlowEvent::Cleared, FlowEvent::Upsert { flows: store.snapshot() }, FlowEvent::TraceLines { lines: store.trace_lines() }]
}

/// Streams flow and trace line events into `channel`. The first message replays everything captured so far.
#[tauri::command]
pub fn subscribe_flows(state: State<'_, AppState>, channel: Channel<Vec<FlowEvent>>) -> u64 {
    let store = Arc::clone(state.core.engine.store());
    let id = state.next_subscription.fetch_add(1, Ordering::Relaxed);

    let task = tauri::async_runtime::spawn(async move {
        // Subscribe before the snapshot so nothing falls in between; duplicates are harmless.
        let mut events = store.subscribe();
        if channel.send(replay(&store)).is_err() {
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
            if channel.send(batch).is_err() {
                return;
            }
        }
    });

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
    let store = Arc::clone(state.core.engine.store());
    // Bodies are decompressed to be searched, which is too slow for an async worker.
    tauri::async_runtime::spawn_blocking(move || store.search(&query, scope)).await.map_err(|e| e.to_string())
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
    let size = tokio::fs::metadata(&path).await.map_err(|e| format!("Cannot open {path}: {e}"))?.len();
    if size > MAX_TEXT_FILE {
        return Err(format!("{path} is too large to show in the editor ({} MB)", size / 1024 / 1024));
    }
    let bytes = tokio::fs::read(&path).await.map_err(|e| format!("Cannot read {path}: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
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
    let devices = state.core.engine.devices();
    devices.remove(ip.parse().map_err(|_| format!("{ip} is not an IP address"))?);
    Ok(devices.snapshot())
}

/// Makes a new token, so a QR code shown or photographed earlier stops working.
/// Devices that are already paired stay paired.
#[tauri::command]
pub fn reset_pairing_token(state: State<'_, AppState>) -> DeviceList {
    let devices = state.core.engine.devices();
    devices.reset_token();
    devices.snapshot()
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
    if settings.port == 0 {
        return Err("The proxy port must be between 1 and 65535".to_string());
    }
    save_json(&state.core.settings_file(), &settings)?;
    let port = settings.port;
    let status = state.core.engine.apply_settings(settings).await;

    // Keep the system proxy pointing at us if the port moved.
    let backup = state.core.system_proxy_backup();
    if status.running && macos_proxy::is_enabled(&backup) {
        tauri::async_runtime::spawn_blocking(move || macos_proxy::enable(&backup, port)).await.map_err(|e| e.to_string())??;
    }
    Ok(state.core.status_with(status))
}

// ---------------------------------------------------------------- this Mac

#[tauri::command]
pub async fn get_ca_info(state: State<'_, AppState>) -> CommandResult<CaInfo> {
    Ok(ca_info(&state).await)
}

#[tauri::command]
pub async fn install_ca_on_mac(state: State<'_, AppState>) -> CommandResult<CaInfo> {
    keychain::install_and_trust(&state.core.engine.ca().cert_path).await?;
    Ok(ca_info(&state).await)
}

/// Shows a file in Finder, selected.
async fn reveal_in_finder(path: &Path) -> CommandResult<()> {
    run("/usr/bin/open", [OsStr::new("-R"), path.as_os_str()], Duration::from_secs(10)).await.map(|_| ())
}

#[tauri::command]
pub async fn reveal_ca(state: State<'_, AppState>) -> CommandResult<()> {
    reveal_in_finder(&state.core.engine.ca().cert_path).await
}

#[tauri::command]
pub async fn set_system_proxy(state: State<'_, AppState>, enabled: bool) -> CommandResult<ProxyStatus> {
    let status = state.core.engine.status().await;
    if enabled && !status.running {
        return Err("The proxy is not running, so it cannot be used as the system proxy".to_string());
    }
    let backup = state.core.system_proxy_backup();
    let port = status.port;
    tauri::async_runtime::spawn_blocking(move || if enabled { macos_proxy::enable(&backup, port) } else { macos_proxy::disable(&backup) })
        .await
        .map_err(|e| e.to_string())??;
    Ok(state.core.status_with(status))
}

// ---------------------------------------------------------------- Android

#[tauri::command]
pub async fn list_android_devices() -> CommandResult<Vec<adb::AndroidDevice>> {
    adb::list_devices().await
}

#[tauri::command]
pub async fn set_android_proxy(state: State<'_, AppState>, serial: String, enabled: bool) -> CommandResult<Vec<adb::AndroidDevice>> {
    let port = state.core.engine.settings().await.port;
    if enabled {
        adb::set_proxy(&serial, port).await?;
    } else {
        adb::clear_proxy(&serial, port).await?;
    }
    adb::list_devices().await
}

#[tauri::command]
pub async fn install_ca_on_android(state: State<'_, AppState>, serial: String) -> CommandResult<String> {
    adb::push_certificate(&serial, &state.core.engine.ca().cert_path).await
}

// ---------------------------------------------------------------- iOS

#[tauri::command]
pub async fn list_ios_simulators() -> CommandResult<Vec<simctl::IosSimulator>> {
    simctl::list_booted().await
}

#[tauri::command]
pub async fn install_ca_on_ios_simulator(state: State<'_, AppState>, udid: String) -> CommandResult<()> {
    simctl::install_root_cert(&udid, &state.core.engine.ca().cert_path).await
}

// ---------------------------------------------------------------- updates

#[tauri::command]
pub fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub fn get_update_prefs(state: State<'_, AppState>) -> UpdatePrefs {
    load_update_prefs(&state.core.data_dir)
}

/// Saves the update preferences and returns them as stored. The proxy is not involved.
#[tauri::command]
pub fn save_update_prefs(state: State<'_, AppState>, prefs: UpdatePrefs) -> CommandResult<UpdatePrefs> {
    let prefs = prefs.validated()?;
    save_json(&state.core.update_file(), &prefs)?;
    Ok(prefs)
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
    let path = Path::new(&path);
    if !path.is_absolute() || !path.is_file() {
        return Err(format!("{} is no longer there", path.display()));
    }
    reveal_in_finder(path).await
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
    let prefs = prefs.validated()?;
    save_json(&state.core.mcp_file(), &prefs)?;
    Ok(state.mcp.apply(prefs).await)
}
