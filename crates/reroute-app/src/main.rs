//! The Reroute window. Ported from `src-tauri/src/main.rs`, the window options of
//! `src-tauri/tauri.conf.json`, and `index.html` (the theme is chosen before the first
//! frame), with the startup of `src-tauri/src/lib.rs` (engine, MCP endpoint, devices
//! watch, system proxy restored on exit; see `bridge`) and of `src/App.tsx` (load, then
//! the flow stream, the menu bar, the window's keys).

// No console window beside the app on Windows in a release build, as the Tauri shell.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod assets;
mod bridge;
mod commands;
mod crash;
#[allow(dead_code)]
mod menu;
mod model;
mod prefs;
mod screens;
mod theme;
mod views;
mod widgets;

use bridge::Host;
use gpui::{
    point, px, size, App, AppContext as _, Bounds, Entity, TitlebarOptions, WindowBounds,
    WindowOptions,
};
use model::app::{AppEvent, AppModel};
use model::devices::Devices;
use model::flows::Flows;
use model::ui::Ui;
use prefs::Prefs;
use views::frame::Frame;

fn main() {
    // Before anything can panic: a crash is written down and the system proxy put back.
    crash::install();
    // Kept alive until the app ends: the engine's listeners are tasks on it.
    let _runtime = match bridge::start_runtime() {
        Ok(runtime) => runtime,
        Err(err) => fail(&format!("could not start the async runtime: {err}")),
    };
    // `--mock`: generated traffic (mock_traffic.rs, from backend.mock.ts). The engine runs
    // on a scratch data folder so the real one is never touched. Other flags are ignored.
    let mock_options =
        reroute_logic::mock_traffic::MockOptions::from_args(std::env::args().skip(1));
    let is_mock = mock_options.is_some();
    let data_dir = if is_mock {
        let dir = reroute_logic::mock_traffic::scratch_data_dir();
        let mut rng = reroute_logic::mock_traffic::Rng::new(reroute_logic::mock_traffic::now_ms());
        if let Err(err) = reroute_logic::mock_traffic::prepare_data_dir(
            &dir,
            reroute_logic::mock_traffic::now_ms(),
            &mut rng,
        ) {
            fail(&err);
        }
        dir
    } else {
        match bridge::data_dir() {
            Some(dir) => dir,
            None => fail("could not find the data folder"),
        }
    };
    // The mock never touches the machine's settings, so a crash under it has none to undo.
    crash::configure(
        &data_dir,
        (!is_mock).then(|| {
            let backup = reroute_host::files::system_proxy_backup(&data_dir);
            Box::new(move || {
                if let Err(err) = reroute_host::system::system_proxy::disable(&backup) {
                    eprintln!("could not restore the system proxy settings: {err}");
                }
            }) as crash::Restore
        }),
    );
    // Started from what the engine will load, as the original read its stored state.
    let mock = mock_options.map(|options| {
        std::sync::Arc::new(reroute_logic::mock_traffic::Mock::starting_from(
            options,
            reroute_logic::mock_traffic::now_ms(),
            reroute_host::files::load_rules(&data_dir),
            reroute_host::files::load_settings(&data_dir).accept_trace_lines,
        ))
    });
    if let Some(mock) = &mock {
        mock.persist_files_in(data_dir.join("mock-files.json"));
    }
    let (host, external_changes) = match bridge::start_host(&data_dir, mock) {
        Ok(started) => started,
        Err(err) => fail(&err),
    };
    // Before any window, as index.html reads localStorage before the page paints.
    let prefs = Prefs::load(&data_dir);

    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            cx.set_global(host);
            bridge::restore_system_proxy_on_quit(cx);
            assets::register_fonts(cx);
            gpui_component::init(cx);
            // Before the window opens, so its first frame is painted in the saved theme, as
            // index.html picks it before the page paints.
            let choice = theme::choice::current_theme_choice(&prefs);
            cx.set_global(prefs);
            theme::apply(choice, cx);

            actions::register_global(cx);
            let bindings = actions::bindings(cx);
            cx.bind_keys(bindings);
            // As in the Tauri app, closing the window ends the app.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let app = cx.new(|_| AppModel {
                is_mock,
                ..AppModel::default()
            });
            let flows = cx.new(|_| Flows::default());
            let devices = cx.new(|_| Devices::default());
            let ui = cx.new(Ui::new);
            model::update::UpdateModel::init(cx);
            model::store::init(cx);
            let menu_bar = menu::MenuBar::start(ui.clone(), app.clone(), cx);
            connect(
                app.clone(),
                flows.clone(),
                devices.clone(),
                external_changes,
                cx,
            );

            cx.open_window(window_options(cx), |window, cx| {
                let frame = cx.new(|cx| Frame::new(app, flows, ui, devices, menu_bar, window, cx));
                cx.new(|cx| gpui_component::Root::new(frame, window, cx))
            })
            .expect("could not open the window");
            cx.activate(true);
        });
}

/// Tauri's setup failing: the app cannot start without its data folder or its root
/// certificate.
fn fail(message: &str) -> ! {
    eprintln!("failed to start Reroute: {message}");
    std::process::exit(1);
}

/// The startup effect of App.tsx: load status, rules and settings, follow what an agent
/// changes (app.ts registers that listener once `load` has set its state, so a change
/// arriving meanwhile is not overwritten by older values), start the flow stream, then
/// the paired devices (the sources column names them) and the MCP status, logging what
/// came up, and the update settings with the automatic checks.
fn connect(
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    devices: Entity<Devices>,
    external_changes: bridge::ExternalChanges,
    cx: &mut App,
) {
    let loaded = app.update(cx, |app, cx| app.load(cx));
    cx.spawn(async move |cx| {
        if let Err(error) = loaded.await {
            app.update(cx, |_, cx| {
                cx.emit(AppEvent::Toast(format!(
                    "Could not reach the proxy engine: {error}"
                )))
            });
            return;
        }
        cx.update(|cx| {
            external_changes.attach(app.clone(), devices.clone(), cx);
            bridge::start_flow_stream(flows, cx);
            let app = app.read(cx);
            let status = app.status.as_ref().map(|status| &status.engine);
            let proxy = match status {
                Some(status) if status.running => format!("listening on port {}", status.port),
                _ => format!(
                    "not running ({})",
                    status
                        .and_then(|status| status.error.as_deref())
                        .unwrap_or("unknown")
                ),
            };
            let count = |len: fn(&reroute_core::Rules) -> usize| app.rules.as_ref().map_or(0, len);
            Host::log(
                "info",
                &format!(
                    "UI connected: proxy {proxy}, {} mocks, {} redirects, {} scripts, {} exposed ports",
                    count(|rules| rules.mocks.len()),
                    count(|rules| rules.redirects.len()),
                    count(|rules| rules.scripts.len()),
                    count(|rules| rules.exposed_ports.len()),
                ),
            );
            // Updates are a side matter: trouble here is logged and never shown.
            model::update::start(cx);
            devices.update(cx, |devices, cx| devices.load(cx));
        });
        let mcp = cx.update(|cx| app.update(cx, |app, cx| app.load_mcp(cx)));
        if let Err(error) = mcp.await {
            Host::log("error", &format!("Could not load the MCP settings: {error}"));
            return;
        }
        cx.update(|cx| {
            if let Some(mcp) = app.read(cx).mcp.as_ref().filter(|mcp| mcp.enabled) {
                match &mcp.error {
                    Some(error) => {
                        Host::log("error", &format!("MCP endpoint is not running: {error}"))
                    }
                    None => Host::log("info", &format!("MCP endpoint listening at {}", mcp.url)),
                }
            }
        });
    })
    .detach();
}

/// `app.windows[0]` of `src-tauri/tauri.conf.json`.
fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1440.), px(900.)),
            cx,
        ))),
        window_min_size: Some(size(px(900.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Reroute".into()),
            // macOS: "titleBarStyle": "Overlay", "hiddenTitle": true. The top bar is
            // drawn under the traffic lights and moves the window itself.
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(18.), views::frame::TRAFFIC_LIGHT_Y)),
        }),
        // The top bar starts window moves itself (views::frame), so AppKit must not
        // treat it as a title bar: it would delay clicks to tell double clicks apart.
        app_owns_titlebar_drag: cfg!(target_os = "macos"),
        ..Default::default()
    }
}
