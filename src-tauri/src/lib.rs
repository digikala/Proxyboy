//! The Proxyboy desktop shell: hosts the proxy engine and exposes it to the web UI.

mod commands;
mod menu;
mod state;

use proxy_core::Engine;
use proxy_host::files;
use proxy_host::mcp::{Change, McpServer, Notify};
use proxy_host::system::system_proxy;
use proxy_host::Core;
use state::AppState;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager, RunEvent};

/// Events telling the window about changes an agent made. The names and payloads mirror
/// `onExternalChange` in `src/lib/backend.tauri.ts`.
const RULES_CHANGED: &str = "rules-changed";
const CAPTURING_CHANGED: &str = "capturing-changed";
/// Sent when a device pairs, and for changes made in the window itself.
const DEVICES_CHANGED: &str = "devices-changed";

pub fn run() {
    let context = tauri::generate_context!();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;

            // If the last run ended without cleanup, the machine still points at a dead proxy.
            let backup = files::system_proxy_backup(&data_dir);
            if system_proxy::is_enabled(&backup) {
                if let Err(err) = system_proxy::disable(&backup) {
                    eprintln!("could not restore the system proxy settings: {err}");
                }
            }

            let engine = Engine::new(&data_dir, files::load_settings(&data_dir), files::load_rules(&data_dir))?;
            // Before any port opens, so a paired device is never turned away at startup.
            engine.devices().restore(files::load_devices(&data_dir));
            // Listeners are tasks on the async runtime, so start from inside it. A busy
            // port is not fatal: the window opens and shows the error.
            tauri::async_runtime::block_on(engine.start());

            let core = Core::new(engine, data_dir);
            let window = app.handle().clone();
            // proxy_host spawns its tasks with tokio, so the watch starts inside Tauri's runtime.
            let runtime = tauri::async_runtime::handle();
            {
                let _inside_runtime = runtime.inner().enter();
                core.keep_devices_saved(move |devices| {
                    if let Err(err) = window.emit(DEVICES_CHANGED, devices) {
                        eprintln!("could not tell the window about a paired device: {err}");
                    }
                });
            }
            // The window only learns about its own changes from the commands it calls;
            // what an agent changes has to be pushed to it.
            let window = app.handle().clone();
            let notify: Notify = Arc::new(move |change| {
                let sent = match change {
                    Change::Rules { rules, status } => window.emit(RULES_CHANGED, serde_json::json!({ "rules": rules, "status": status })),
                    Change::Capturing(capturing) => window.emit(CAPTURING_CHANGED, capturing),
                };
                if let Err(err) = sent {
                    eprintln!("could not tell the window about a change: {err}");
                }
            });
            let mcp = Arc::new(McpServer::new(core.clone(), notify));
            // Like the proxy's port, a busy one is shown in Settings instead of being fatal.
            tauri::async_runtime::block_on(mcp.apply(files::load_mcp_prefs(&core.data_dir)));

            app.manage(AppState { core, mcp, subscriptions: Mutex::new(HashMap::new()), next_subscription: AtomicU64::new(1) });
            menu::install(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::frontend_log,
            commands::get_status,
            commands::subscribe_flows,
            commands::unsubscribe_flows,
            commands::get_flow,
            commands::search_flows,
            commands::clear_flows,
            commands::set_capturing,
            commands::get_rules,
            commands::save_rules,
            commands::get_devices,
            commands::remove_device,
            commands::reset_pairing_token,
            commands::preview_redirect,
            commands::read_text_file,
            commands::write_mock_file,
            commands::get_script_logs,
            commands::clear_script_logs,
            commands::get_settings,
            commands::save_settings,
            commands::get_ca_info,
            commands::install_ca_on_mac,
            commands::reveal_ca,
            commands::set_system_proxy,
            commands::list_android_devices,
            commands::set_android_proxy,
            commands::install_ca_on_android,
            commands::list_ios_simulators,
            commands::install_ca_on_ios_simulator,
            commands::get_app_version,
            commands::get_update_prefs,
            commands::save_update_prefs,
            commands::check_for_update,
            commands::download_update,
            commands::reveal_downloaded_update,
            commands::get_mcp_status,
            commands::save_mcp_prefs,
            menu::set_menu_state,
        ])
        .build(context)
        .expect("failed to start Proxyboy");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Leave the machine's network settings the way we found them.
            if let Some(state) = app.try_state::<AppState>() {
                if let Err(err) = system_proxy::disable(&state.core.system_proxy_backup()) {
                    eprintln!("could not restore the system proxy settings: {err}");
                }
            }
        }
    });
}
