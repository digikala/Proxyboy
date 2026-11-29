//! The themes. The tokens are those of `src/index.css` (see `palettes.rs`); the list,
//! labels and bases are `THEMES` of `src/lib/theme.ts`. The rest of theme.ts (parsing a
//! saved choice, the command bar's names) is WP4.
//!
//! One theme is painted at a time and it is app-wide, so it is a gpui global
//! (`AppTheme`), read in `render` through `cx.tokens()`. Applying one also restyles
//! gpui-component's own `Theme` and tells the native window whether it is dark or light.

#[allow(dead_code)]
pub mod choice;
#[allow(dead_code)]
pub mod code;
mod palettes;

pub use palettes::{Palette, Tokens};

use gpui::{px, App, Global, WindowAppearance};
use gpui_component::{Theme, ThemeMode};

use crate::assets;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Dark,
    Light,
    Dim,
    Contrast,
    Paper,
    Tide,
}

/// Dark or light: all the native window and the editor can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeBase {
    Dark,
    Light,
}

/// What the user chose: a theme, or plain dark or light as macOS has it at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Theme(ThemeId),
    System,
}

pub struct ThemeInfo {
    pub id: ThemeId,
    /// The id of `THEMES` in theme.ts, also the value saved under `theme`.
    // Read by the palette test now; prefs (WP4) reads and writes it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub key: &'static str,
    pub label: &'static str,
    pub base: ThemeBase,
    pub palette: &'static Palette,
}

/// Every theme, in the order the picker and the command bar offer them.
pub const THEMES: [ThemeInfo; 6] = [
    ThemeInfo {
        id: ThemeId::Dark,
        key: "dark",
        label: "Dark",
        base: ThemeBase::Dark,
        palette: &palettes::DARK,
    },
    ThemeInfo {
        id: ThemeId::Light,
        key: "light",
        label: "Light",
        base: ThemeBase::Light,
        palette: &palettes::LIGHT,
    },
    ThemeInfo {
        id: ThemeId::Dim,
        key: "dim",
        label: "Dim",
        base: ThemeBase::Dark,
        palette: &palettes::DIM,
    },
    ThemeInfo {
        id: ThemeId::Contrast,
        key: "contrast",
        label: "High contrast",
        base: ThemeBase::Dark,
        palette: &palettes::CONTRAST,
    },
    ThemeInfo {
        id: ThemeId::Paper,
        key: "paper",
        label: "Paper",
        base: ThemeBase::Light,
        palette: &palettes::PAPER,
    },
    ThemeInfo {
        id: ThemeId::Tide,
        key: "tide",
        label: "Tide",
        base: ThemeBase::Dark,
        palette: &palettes::TIDE,
    },
];

impl ThemeId {
    pub fn info(self) -> &'static ThemeInfo {
        THEMES
            .iter()
            .find(|t| t.id == self)
            .expect("every theme is listed")
    }

    pub fn base(self) -> ThemeBase {
        self.info().base
    }
}

/// The theme in effect and the choice that led to it.
pub struct AppTheme {
    pub choice: ThemeChoice,
    pub id: ThemeId,
    pub tokens: Tokens,
}

impl Global for AppTheme {}

pub trait ActiveTokens {
    /// The painted theme's colours.
    fn tokens(&self) -> &Tokens;
}

impl ActiveTokens for App {
    fn tokens(&self) -> &Tokens {
        &self.global::<AppTheme>().tokens
    }
}

fn system_theme(appearance: WindowAppearance) -> ThemeId {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeId::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeId::Dark,
    }
}

/// Paints `choice` everywhere and holds the native window to its base, or lets the
/// window follow macOS again for `System` (`applyThemeChoice` and `syncWindowTheme`).
/// Saving the choice is the caller's (prefs, WP4).
pub fn apply(choice: ThemeChoice, cx: &mut App) {
    // A window held to one appearance reports it as the system's, so release it before
    // asking what the system has.
    let id = match choice {
        ThemeChoice::Theme(id) => {
            cx.set_window_appearance(Some(match id.base() {
                ThemeBase::Dark => WindowAppearance::Dark,
                ThemeBase::Light => WindowAppearance::Light,
            }));
            id
        }
        ThemeChoice::System => {
            cx.set_window_appearance(None);
            system_theme(cx.window_appearance())
        }
    };
    paint(choice, id, cx);
}

/// macOS switched between dark and light. Only a window following it changes.
pub fn system_appearance_changed(appearance: WindowAppearance, cx: &mut App) {
    if !cx.has_global::<AppTheme>() || cx.global::<AppTheme>().choice != ThemeChoice::System {
        return;
    }
    let id = system_theme(appearance);
    if cx.global::<AppTheme>().id != id {
        paint(ThemeChoice::System, id, cx);
    }
}

fn paint(choice: ThemeChoice, id: ThemeId, cx: &mut App) {
    let tokens = Tokens::from(id.info().palette);
    sync_component_theme(&tokens, id.base(), cx);
    cx.set_global(AppTheme { choice, id, tokens });
    cx.refresh_windows();
}

/// gpui-component paints its widgets from its own `Theme`. Its colours are set from the
/// tokens here, never from its built-in themes: `Theme::change` and
/// `Theme::sync_system_appearance` would load those, so they are not called. The full
/// mapping is WP6; this covers the surfaces, text, lines, focus and fonts.
fn sync_component_theme(t: &Tokens, base: ThemeBase, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.mode = match base {
            ThemeBase::Dark => ThemeMode::Dark,
            ThemeBase::Light => ThemeMode::Light,
        };
        theme.font_family = assets::SANS.into();
        theme.font_size = px(13.);
        theme.mono_font_family = assets::MONO.into();
        theme.mono_font_size = px(12.);
        let c = &mut theme.colors;
        c.background = t.bg;
        c.foreground = t.fg;
        c.border = t.line;
        c.input = t.strong;
        c.ring = t.wire;
        c.caret = t.fg;
        c.selection = t.wire_bg;
        c.muted = t.raised;
        c.muted_foreground = t.muted;
        c.popover = t.menu;
        c.popover_foreground = t.fg;
        c.overlay = t.scrim;
        c.scrollbar_thumb = t.scroll;
        c.scrollbar_thumb_hover = t.scroll_hover;
        c.link = t.wire;
        c.danger = t.err;
        c.warning = t.warn;
        c.title_bar = t.panel;
        c.title_bar_border = t.line;
        c.status_bar = t.panel;
        c.status_bar_border = t.line;
        c.sidebar = t.sidebar;
        c.sidebar_border = t.line;
        c.sidebar_foreground = t.fg;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The palettes were generated from src/index.css; until the cutover removes it,
    /// they must not drift from it. A token a theme block leaves out keeps dark's value.
    #[test]
    fn palettes_match_index_css() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/index.css");
        let Ok(css) = std::fs::read_to_string(path) else {
            return;
        };
        let block = |selector: &str| -> Vec<(String, u32)> {
            let start = css.find(selector).expect("theme block");
            let open = start + css[start..].find('{').unwrap();
            let close = open + css[open..].find('}').unwrap();
            css[open + 1..close]
                .lines()
                .filter_map(|line| {
                    let line = line.trim().strip_prefix("--color-")?;
                    let (name, value) = line.split_once(':')?;
                    let hex = value.trim().trim_end_matches(';').strip_prefix('#')?;
                    let hex = if hex.len() == 6 {
                        format!("{hex}ff")
                    } else {
                        hex.to_string()
                    };
                    Some((
                        name.replace('-', "_"),
                        u32::from_str_radix(&hex, 16).unwrap(),
                    ))
                })
                .collect()
        };
        let field = |p: &Palette, name: &str| -> u32 {
            palette_field(p, name).unwrap_or_else(|| panic!("no token {name}"))
        };
        let dark = block("@theme");
        assert_eq!(dark.len(), 37);
        for (name, value) in &dark {
            assert_eq!(field(&palettes::DARK, name), *value, "dark {name}");
        }
        for info in &THEMES[1..] {
            let own = block(&format!(":root[data-theme=\"{}\"]", info.key));
            for (name, value) in &dark {
                let want = own
                    .iter()
                    .find(|(n, _)| n == name)
                    .map_or(*value, |(_, v)| *v);
                assert_eq!(field(info.palette, name), want, "{} {name}", info.key);
            }
        }
    }

    fn palette_field(p: &Palette, name: &str) -> Option<u32> {
        Some(match name {
            "bg" => p.bg,
            "panel" => p.panel,
            "sidebar" => p.sidebar,
            "raised" => p.raised,
            "raised_hover" => p.raised_hover,
            "raised_active" => p.raised_active,
            "field" => p.field,
            "menu" => p.menu,
            "select" => p.select,
            "stripe" => p.stripe,
            "hover" => p.hover,
            "tint" => p.tint,
            "inset" => p.inset,
            "line" => p.line,
            "strong" => p.strong,
            "fg" => p.fg,
            "muted" => p.muted,
            "faint" => p.faint,
            "signal" => p.signal,
            "on_signal" => p.on_signal,
            "signal_fg" => p.signal_fg,
            "signal_dot" => p.signal_dot,
            "signal_bg" => p.signal_bg,
            "signal_line" => p.signal_line,
            "wire" => p.wire,
            "wire_bg" => p.wire_bg,
            "script" => p.script,
            "warn" => p.warn,
            "err" => p.err,
            "err_bg" => p.err_bg,
            "switch_off" => p.switch_off,
            "mark" => p.mark,
            "mark_dim" => p.mark_dim,
            "on_mark" => p.on_mark,
            "scroll" => p.scroll,
            "scroll_hover" => p.scroll_hover,
            "scrim" => p.scrim,
            _ => return None,
        })
    }
}
