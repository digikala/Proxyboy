//! The Proxyboy window. Ported from `src-tauri/src/main.rs`, the window options of
//! `src-tauri/tauri.conf.json`, and `index.html` (the theme is chosen before the first
//! frame), with the startup of `src-tauri/src/lib.rs` (engine, MCP endpoint, devices
//! watch, system proxy restored on exit; see `bridge`) and of `src/App.tsx` (load, then
//! the flow stream). The frame is still placeholders.

mod assets;
mod bridge;
#[allow(dead_code)]
mod logic;
mod model;
#[allow(dead_code)]
mod prefs;
mod theme;
mod views;
mod widgets;

use bridge::Host;
use gpui::{
    actions, point, px, size, Action, App, AppContext as _, Bounds, Entity, KeyBinding, Menu,
    MenuItem, TitlebarOptions, WindowBounds, WindowOptions,
};
use model::app::{AppEvent, AppModel};
use model::devices::Devices;
use model::flows::Flows;
use theme::{AppTheme, ThemeChoice, THEMES};
use views::frame::Frame;

actions!(proxyboy, [Quit]);

/// The menu's `theme:<id>` items (`THEME_PREFIX` in src-tauri/src/menu.rs): the theme
/// command of the command bar (`menuAction` in src/lib/menu.ts).
#[derive(Clone, PartialEq, Action)]
#[action(namespace = proxyboy, no_json)]
struct SetTheme {
    id: ThemeChoice,
}

fn main() {
    // Kept alive until the app ends: the engine's listeners are tasks on it.
    let _runtime = match bridge::start_runtime() {
        Ok(runtime) => runtime,
        Err(err) => fail(&format!("could not start the async runtime: {err}")),
    };
    let Some(data_dir) = bridge::data_dir() else {
        fail("could not find the data folder");
    };
    let (host, external_changes) = match bridge::start_host(&data_dir) {
        Ok(started) => started,
        Err(err) => fail(&err),
    };

    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            cx.set_global(host);
            bridge::restore_system_proxy_on_quit(cx);
            assets::register_fonts(cx);
            gpui_component::init(cx);
            // Before the window opens, so its first frame is painted in the right theme, as
            // index.html picks it before the page paints. WP4 reads the saved choice from
            // ui-prefs.json here; until then the window follows macOS.
            theme::apply(ThemeChoice::System, cx);

            cx.on_action(|_: &Quit, cx| cx.quit());
            // WP4 saves the choice to ui-prefs.json here (ui.ts `setTheme`).
            cx.on_action(|action: &SetTheme, cx| {
                theme::apply(action.id, cx);
                set_menus(cx);
            });
            cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
            set_menus(cx);
            // As in the Tauri app, closing the window ends the app.
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let app = cx.new(|_| AppModel::default());
            let flows = cx.new(|_| Flows::default());
            let devices = cx.new(|_| Devices::default());
            connect(app.clone(), flows, devices, external_changes, cx);

            cx.open_window(window_options(cx), |window, cx| {
                let frame = cx.new(|cx| Frame::new(app, window, cx));
                cx.new(|cx| gpui_component::Root::new(frame, window, cx))
            })
            .expect("could not open the window");
            cx.activate(true);
        });
}

/// Tauri's setup failing: the app cannot start without its data folder or its root
/// certificate.
fn fail(message: &str) -> ! {
    eprintln!("failed to start Proxyboy: {message}");
    std::process::exit(1);
}

/// The startup effect of App.tsx: load status, rules and settings, follow what an agent
/// changes (app.ts registers that listener once `load` has set its state, so a change
/// arriving meanwhile is not overwritten by older values), start the flow stream, then
/// the paired devices (the sources column names them) and the MCP status, logging what
/// came up. Updates are WP21.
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
            let count = |len: fn(&proxy_core::Rules) -> usize| app.rules.as_ref().map_or(0, len);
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

/// The menu bar of src-tauri/src/menu.rs, so far only Quit and View > Theme; the rest,
/// and `MenuState` driving it, is WP7. Set again whenever a check mark moves.
fn set_menus(cx: &mut App) {
    let chosen = cx.global::<AppTheme>().choice;
    // `menuThemes` of src/lib/menu.ts: every theme, then following the system.
    let themes = THEMES
        .iter()
        .map(|info| (ThemeChoice::Theme(info.id), info.label.to_string()))
        .chain([(ThemeChoice::System, format!("Match {}", os_name()))])
        .map(|(id, label)| MenuItem::action(label, SetTheme { id }).checked(id == chosen));
    cx.set_menus([
        Menu::new("Proxyboy").items([MenuItem::action("Quit Proxyboy", Quit)]),
        Menu::new("View").items([MenuItem::submenu(Menu::new("Theme").items(themes))]),
    ]);
}

/// `OS` of src/lib/platform.ts. WP4 ports platform.ts and this moves there.
fn os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "macOS"
    }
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
            title: Some("Proxyboy".into()),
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
