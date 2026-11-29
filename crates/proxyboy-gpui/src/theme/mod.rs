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
use gpui_component::{Theme, ThemeColor, ThemeMode};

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
    // The code editors' syntax colours and gutter (codeTheme.ts).
    let highlight = code::highlight_theme(id);
    Theme::update(cx, |theme| theme.highlight_theme = highlight);
    cx.set_global(AppTheme { choice, id, tokens });
    cx.refresh_windows();
}

/// gpui-component paints its widgets from its own `Theme`. Its colours are set from the
/// tokens here, never from its built-in themes: `Theme::change` and
/// `Theme::sync_system_appearance` would load those, so they are not called.
///
/// Every colour of `ThemeColor` is mapped, so no widget falls back to a built-in Light
/// value under a dark theme. The signal rule holds here too: `primary` is fg, not lime
/// (a "primary" control is not Proxyboy acting); only a switch that is on is signal.
fn sync_component_theme(t: &Tokens, base: ThemeBase, cx: &mut App) {
    // Setting the mode loads that mode's registered (built-in) theme over the colours, so
    // the mode goes first and the colours are set after it (`Theme::update`'s contract).
    Theme::update(cx, |theme| {
        theme.mode = match base {
            ThemeBase::Dark => ThemeMode::Dark,
            ThemeBase::Light => ThemeMode::Light,
        };
    });
    Theme::update(cx, |theme| {
        theme.font_family = assets::SANS.into();
        theme.font_size = px(13.);
        theme.mono_font_family = assets::MONO.into();
        theme.mono_font_size = px(12.);
        // ui.tsx: fields, buttons and the select are `rounded-[5px]`, the dialog
        // `rounded-[10px]`.
        theme.radius = px(5.);
        theme.radius_lg = px(10.);
        theme.shadow = true;
        // index.css draws no ring around a focused field, only its border in wire
        // (`focus:border-wire focus:outline-none`).
        theme.focus_ring = false;
        theme.transparent = gpui::transparent_black();
        map_colors(&mut theme.colors, t);
    });
}

fn map_colors(c: &mut ThemeColor, t: &Tokens) {
    let tinted = |color: gpui::Hsla| color.opacity(0.14);

    // Surfaces and text.
    c.background = t.bg;
    c.foreground = t.fg;
    c.border = t.line;
    c.input = t.strong;
    c.ring = t.wire;
    c.caret = t.fg;
    c.selection = t.wire_bg;
    c.muted = t.raised;
    // What gpui-component paints in its secondary colour is a field's placeholder,
    // which index.css paints `placeholder:text-faint`.
    c.muted_foreground = t.faint;
    c.popover = t.menu;
    c.popover_foreground = t.fg;
    c.overlay = t.scrim;
    c.window_border = t.line;
    c.drag_border = t.wire;
    c.drop_target = t.wire_bg;
    c.skeleton = t.raised;
    c.accordion = t.panel;
    c.group_box = t.panel;
    c.group_box_foreground = t.fg;
    c.description_list_label = t.panel;
    c.description_list_label_foreground = t.muted;

    // Intents. Primary is the page's inverted ink (the chosen segment of `Segmented`),
    // secondary and the plain button are `raised` (ui.tsx `Button` variant raised).
    c.primary = t.fg;
    c.primary_hover = t.fg.opacity(0.9);
    c.primary_active = t.fg.opacity(0.8);
    c.primary_foreground = t.bg;
    c.secondary = t.raised;
    c.secondary_hover = t.raised_hover;
    c.secondary_active = t.raised_active;
    c.secondary_foreground = t.fg;
    c.accent = t.select;
    c.accent_foreground = t.fg;
    c.danger = t.err;
    c.danger_hover = t.err.opacity(0.9);
    c.danger_active = t.err.opacity(0.8);
    c.danger_foreground = t.bg;
    c.warning = t.warn;
    c.warning_hover = t.warn.opacity(0.9);
    c.warning_active = t.warn.opacity(0.8);
    c.warning_foreground = t.bg;
    c.info = t.wire;
    c.info_hover = t.wire.opacity(0.9);
    c.info_active = t.wire.opacity(0.8);
    c.info_foreground = t.bg;
    // "Success" is not Proxyboy acting, so it is not lime: plain ink.
    c.success = t.fg;
    c.success_hover = t.fg.opacity(0.9);
    c.success_active = t.fg.opacity(0.8);
    c.success_foreground = t.bg;
    c.link = t.wire;
    c.link_hover = t.wire;
    c.link_active = t.wire;

    // Buttons, by the same intents.
    c.button = t.raised;
    c.button_hover = t.raised_hover;
    c.button_active = t.raised_active;
    c.button_foreground = t.fg;
    c.button_primary = c.primary;
    c.button_primary_hover = c.primary_hover;
    c.button_primary_active = c.primary_active;
    c.button_primary_foreground = c.primary_foreground;
    c.button_secondary = c.secondary;
    c.button_secondary_hover = c.secondary_hover;
    c.button_secondary_active = c.secondary_active;
    c.button_secondary_foreground = c.secondary_foreground;
    c.button_danger = c.danger;
    c.button_danger_hover = c.danger_hover;
    c.button_danger_active = c.danger_active;
    c.button_danger_foreground = c.danger_foreground;
    c.button_warning = c.warning;
    c.button_warning_hover = c.warning_hover;
    c.button_warning_active = c.warning_active;
    c.button_warning_foreground = c.warning_foreground;
    c.button_info = c.info;
    c.button_info_hover = c.info_hover;
    c.button_info_active = c.info_active;
    c.button_info_foreground = c.info_foreground;
    c.button_success = c.success;
    c.button_success_hover = c.success_hover;
    c.button_success_active = c.success_active;
    c.button_success_foreground = c.success_foreground;

    // Lists (the select's menu) and tables: rows on the menu surface, the chosen row
    // `bg-select`, hover `bg-hover`, stripes `bg-stripe`, headers on panel in faint.
    c.list = t.menu;
    c.list_active = t.select;
    c.list_active_border = t.wire;
    c.list_even = t.stripe;
    c.list_head = t.panel;
    c.list_hover = t.hover;
    c.list_highlight_foreground = t.fg;
    c.table = t.bg;
    c.table_active = t.select;
    c.table_active_border = t.wire;
    c.table_even = t.stripe;
    c.table_head = t.panel;
    c.table_head_foreground = t.faint;
    c.table_foot = t.panel;
    c.table_foot_foreground = t.faint;
    c.table_hover = t.hover;
    c.table_row_border = t.line;

    // Tabs (ui.tsx `Tabs`: the chosen tab fg, the others faint).
    c.tab = gpui::transparent_black();
    c.tab_active = gpui::transparent_black();
    c.tab_active_foreground = t.fg;
    c.tab_foreground = t.faint;
    c.tab_bar = t.panel;
    c.tab_bar_segmented = t.raised;

    // On and off: a switch that is on is Proxyboy acting.
    c.switch = t.switch_off;
    c.switch_thumb = t.on_signal;
    c.slider_bar = t.wire;
    c.slider_thumb = t.fg;
    c.progress_bar = t.wire;

    c.scrollbar = gpui::transparent_black();
    c.scrollbar_thumb = t.scroll;
    c.scrollbar_thumb_hover = t.scroll_hover;

    c.title_bar = t.panel;
    c.title_bar_border = t.line;
    c.status_bar = t.panel;
    c.status_bar_border = t.line;
    c.sidebar = t.sidebar;
    c.sidebar_border = t.line;
    c.sidebar_foreground = t.fg;
    c.sidebar_accent = t.select;
    c.sidebar_accent_foreground = t.fg;
    c.sidebar_primary = t.fg;
    c.sidebar_primary_foreground = t.bg;

    // Charts and the named colours, onto the palette's few hues.
    c.chart_1 = t.wire;
    c.chart_2 = t.muted;
    c.chart_3 = t.warn;
    c.chart_4 = t.err;
    c.chart_5 = t.script;
    c.chart_bullish = t.wire;
    c.chart_bearish = t.err;
    c.chart_grid = t.line;
    c.red = t.err;
    c.red_light = t.err_bg;
    c.green = t.fg;
    c.green_light = t.tint;
    c.blue = t.wire;
    c.blue_light = t.wire_bg;
    c.yellow = t.warn;
    c.yellow_light = tinted(t.warn);
    c.magenta = t.script;
    c.magenta_light = tinted(t.script);
    c.cyan = t.wire;
    c.cyan_light = t.wire_bg;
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

    /// The signal rule in gpui-component's colours: nothing it might draw on its own
    /// (a primary button, a success alert, a chart) is lime.
    #[test]
    fn component_colors_keep_lime_for_proxyboy_acting() {
        for info in &THEMES {
            let t = Tokens::from(info.palette);
            let mut c = ThemeColor::default();
            map_colors(&mut c, &t);
            for (name, color) in [
                ("primary", c.primary),
                ("success", c.success),
                ("green", c.green),
                ("chart_2", c.chart_2),
                ("chart_bullish", c.chart_bullish),
                ("button_primary", c.button_primary),
                ("button_success", c.button_success),
                ("list_active", c.list_active),
                ("accent", c.accent),
            ] {
                assert!(
                    color != t.signal && color != t.signal_fg,
                    "{} {name} is lime",
                    info.key
                );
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
