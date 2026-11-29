//! The widget gallery: every widget of `src/widgets` in every state, in all six themes.
//!
//! ```sh
//! cargo run -p proxyboy-gpui --example gallery
//! ```
//!
//! An example rather than a flag of the app, so it starts without the engine, the data
//! folder or the system proxy: it compiles the app's theme, logic and widget modules by
//! path and opens only the gallery window (`widgets::gallery`).

// The modules are the app's; the gallery uses only part of them.
#![allow(dead_code)]

#[path = "../src/assets.rs"]
mod assets;
#[path = "../src/logic/mod.rs"]
mod logic;
#[path = "../src/prefs.rs"]
mod prefs;
#[path = "../src/theme/mod.rs"]
mod theme;
#[path = "../src/widgets/mod.rs"]
mod widgets;

#[path = "../src/views/context_menu.rs"]
pub mod context_menu;

/// The one view the widgets use, where the app has it (`crate::views::context_menu`).
mod views {
    pub use super::context_menu;
}

use gpui::{App, KeyBinding};

gpui::actions!(gallery, [Quit]);

fn main() {
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            assets::register_fonts(cx);
            gpui_component::init(cx);
            theme::apply(theme::ThemeChoice::System, cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            widgets::gallery::open(cx);
        });
}
