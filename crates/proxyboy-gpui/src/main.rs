//! The Proxyboy window. Ported from `src-tauri/src/main.rs`, the window options of
//! `src-tauri/tauri.conf.json`, and `index.html` (the theme is chosen before the first
//! frame). WP0 spike: the frame is placeholders; the engine is not started yet (WP2).

mod assets;
#[allow(dead_code)]
mod logic;
#[allow(dead_code)]
mod prefs;
mod theme;
mod views;

use gpui::{
    actions, point, px, size, Action, App, AppContext as _, Bounds, KeyBinding, Menu, MenuItem,
    TitlebarOptions, WindowBounds, WindowOptions,
};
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
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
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

            cx.open_window(window_options(cx), |window, cx| {
                let frame = cx.new(|cx| Frame::new(window, cx));
                cx.new(|cx| gpui_component::Root::new(frame, window, cx))
            })
            .expect("could not open the window");
            cx.activate(true);
        });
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
