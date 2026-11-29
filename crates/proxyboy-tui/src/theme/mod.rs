//! The themes, as ratatui colours. Ported from `crates/proxyboy-app/src/theme/mod.rs`
//! and `palettes.rs`: the identity (`ThemeId`, `THEMES`, the choices) is
//! `proxyboy_logic::theme`, the palettes are `palettes.rs`, and what is left here is
//! one `Theme` of `ratatui::style::Color`s per theme and the styles the widgets draw
//! with (ARCHITECTURE.md D8).
//!
//! A terminal cell has no alpha, so every translucent token of the CSS (`stripe`,
//! `hover`, `signal_bg`, `wire_bg`, `err_bg`, `scrim` …) is composited over the theme's
//! `bg` once, when the theme is built. The signal rule holds: lime means Proxyboy is
//! acting, nothing else is lime.
//!
//! Without true colour (`COLORTERM` neither `truecolor` nor `24bit`) the theme is
//! `downgraded()` to the nearest of the 256 indexed colours at start.

// The frame and the views draw with these from WP5 on; until then only the widgets'
// tests and the gallery do.
#![allow(dead_code)]

pub mod code;
mod downgrade;
mod palettes;
mod system;

pub use downgrade::nearest_indexed;
pub use palettes::Palette;
pub use proxyboy_logic::theme::*;
#[allow(unused_imports)] // The frame reads these from WP5 on.
pub use system::{system_is_dark, system_is_dark_from};

use proxyboy_core::flow::FlowTag;
use proxyboy_logic::tools::RuleTool;
use ratatui::style::{Color, Modifier, Style};

/// The colours of a theme. The identity (`ThemeId`, `THEMES`, the choices) is
/// `proxyboy_logic::theme`; the palettes are painting and stay here.
pub fn palette(id: ThemeId) -> &'static Palette {
    match id {
        ThemeId::Dark => &palettes::DARK,
        ThemeId::Light => &palettes::LIGHT,
        ThemeId::Dim => &palettes::DIM,
        ThemeId::Contrast => &palettes::CONTRAST,
        ThemeId::Paper => &palettes::PAPER,
        ThemeId::Tide => &palettes::TIDE,
    }
}

/// A token of the palette, by the CSS name (`--color-raised-hover` is `RaisedHover`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    Bg,
    Panel,
    Sidebar,
    Raised,
    RaisedHover,
    RaisedActive,
    Field,
    Menu,
    Select,
    Stripe,
    Hover,
    Tint,
    Inset,
    Line,
    Strong,
    Fg,
    Muted,
    Faint,
    Signal,
    OnSignal,
    SignalFg,
    SignalDot,
    SignalBg,
    SignalLine,
    Wire,
    WireBg,
    Script,
    Warn,
    Err,
    ErrBg,
    SwitchOff,
    Mark,
    MarkDim,
    OnMark,
    Scroll,
    ScrollHover,
    Scrim,
}

/// A theme as ratatui colours, what the widgets paint with. One field per token of the
/// palette, with the CSS names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub id: ThemeId,
    pub bg: Color,
    pub panel: Color,
    pub sidebar: Color,
    pub raised: Color,
    pub raised_hover: Color,
    pub raised_active: Color,
    pub field: Color,
    pub menu: Color,
    pub select: Color,
    pub stripe: Color,
    pub hover: Color,
    pub tint: Color,
    pub inset: Color,
    pub line: Color,
    pub strong: Color,
    pub fg: Color,
    pub muted: Color,
    pub faint: Color,
    pub signal: Color,
    pub on_signal: Color,
    pub signal_fg: Color,
    pub signal_dot: Color,
    pub signal_bg: Color,
    pub signal_line: Color,
    pub wire: Color,
    pub wire_bg: Color,
    pub script: Color,
    pub warn: Color,
    pub err: Color,
    pub err_bg: Color,
    pub switch_off: Color,
    pub mark: Color,
    pub mark_dim: Color,
    pub on_mark: Color,
    pub scroll: Color,
    pub scroll_hover: Color,
    pub scrim: Color,
}

/// `0xRRGGBBAA` composited over `bg` (opaque), as a terminal colour.
fn over(hex: u32, bg: u32) -> Color {
    let channel = |value: u32, shift: u32| ((value >> shift) & 0xff) as f32;
    let alpha = channel(hex, 0) / 255.;
    let blend = |shift: u32| {
        let top = channel(hex, shift);
        let under = channel(bg, shift);
        (top * alpha + under * (1. - alpha)).round() as u8
    };
    Color::Rgb(blend(24), blend(16), blend(8))
}

impl Theme {
    /// The theme of `id`, in true colour.
    pub fn of(id: ThemeId) -> Self {
        Self::from_palette(id, palette(id))
    }

    pub fn dark() -> Self {
        Self::of(ThemeId::Dark)
    }

    pub fn light() -> Self {
        Self::of(ThemeId::Light)
    }

    pub fn dim() -> Self {
        Self::of(ThemeId::Dim)
    }

    pub fn contrast() -> Self {
        Self::of(ThemeId::Contrast)
    }

    pub fn paper() -> Self {
        Self::of(ThemeId::Paper)
    }

    pub fn tide() -> Self {
        Self::of(ThemeId::Tide)
    }

    /// The theme a choice paints: the theme itself, or for `System` plain dark or light
    /// as the terminal has it (`system_is_dark`, which decides Q1 of ARCHITECTURE.md).
    pub fn for_choice(choice: ThemeChoice, system_is_dark: bool) -> Self {
        Self::of(theme_for_choice(choice, system_is_dark))
    }

    fn from_palette(id: ThemeId, p: &Palette) -> Self {
        let c = |hex: u32| over(hex, p.bg);
        Self {
            id,
            bg: c(p.bg),
            panel: c(p.panel),
            sidebar: c(p.sidebar),
            raised: c(p.raised),
            raised_hover: c(p.raised_hover),
            raised_active: c(p.raised_active),
            field: c(p.field),
            menu: c(p.menu),
            select: c(p.select),
            stripe: c(p.stripe),
            hover: c(p.hover),
            tint: c(p.tint),
            inset: c(p.inset),
            line: c(p.line),
            strong: c(p.strong),
            fg: c(p.fg),
            muted: c(p.muted),
            faint: c(p.faint),
            signal: c(p.signal),
            on_signal: c(p.on_signal),
            signal_fg: c(p.signal_fg),
            signal_dot: c(p.signal_dot),
            signal_bg: c(p.signal_bg),
            signal_line: c(p.signal_line),
            wire: c(p.wire),
            wire_bg: c(p.wire_bg),
            script: c(p.script),
            warn: c(p.warn),
            err: c(p.err),
            err_bg: c(p.err_bg),
            switch_off: c(p.switch_off),
            mark: c(p.mark),
            mark_dim: c(p.mark_dim),
            on_mark: c(p.on_mark),
            scroll: c(p.scroll),
            scroll_hover: c(p.scroll_hover),
            scrim: c(p.scrim),
        }
    }

    /// The same theme with every colour mapped to the nearest of the 256 indexed
    /// colours, for a terminal without true colour.
    pub fn downgraded(&self) -> Self {
        let mut theme = self.clone();
        theme.map_colors(|c| match c {
            Color::Rgb(r, g, b) => Color::Indexed(nearest_indexed(r, g, b)),
            other => other,
        });
        theme
    }

    /// The theme for this terminal: true colour where `COLORTERM` says so, else the
    /// 256-colour version.
    pub fn for_terminal(self) -> Self {
        if terminal_has_truecolor() {
            self
        } else {
            self.downgraded()
        }
    }

    fn map_colors(&mut self, f: impl Fn(Color) -> Color) {
        for token in Token::ALL {
            let slot = self.slot(token);
            *slot = f(*slot);
        }
    }

    fn slot(&mut self, token: Token) -> &mut Color {
        match token {
            Token::Bg => &mut self.bg,
            Token::Panel => &mut self.panel,
            Token::Sidebar => &mut self.sidebar,
            Token::Raised => &mut self.raised,
            Token::RaisedHover => &mut self.raised_hover,
            Token::RaisedActive => &mut self.raised_active,
            Token::Field => &mut self.field,
            Token::Menu => &mut self.menu,
            Token::Select => &mut self.select,
            Token::Stripe => &mut self.stripe,
            Token::Hover => &mut self.hover,
            Token::Tint => &mut self.tint,
            Token::Inset => &mut self.inset,
            Token::Line => &mut self.line,
            Token::Strong => &mut self.strong,
            Token::Fg => &mut self.fg,
            Token::Muted => &mut self.muted,
            Token::Faint => &mut self.faint,
            Token::Signal => &mut self.signal,
            Token::OnSignal => &mut self.on_signal,
            Token::SignalFg => &mut self.signal_fg,
            Token::SignalDot => &mut self.signal_dot,
            Token::SignalBg => &mut self.signal_bg,
            Token::SignalLine => &mut self.signal_line,
            Token::Wire => &mut self.wire,
            Token::WireBg => &mut self.wire_bg,
            Token::Script => &mut self.script,
            Token::Warn => &mut self.warn,
            Token::Err => &mut self.err,
            Token::ErrBg => &mut self.err_bg,
            Token::SwitchOff => &mut self.switch_off,
            Token::Mark => &mut self.mark,
            Token::MarkDim => &mut self.mark_dim,
            Token::OnMark => &mut self.on_mark,
            Token::Scroll => &mut self.scroll,
            Token::ScrollHover => &mut self.scroll_hover,
            Token::Scrim => &mut self.scrim,
        }
    }

    /// The colour of a token.
    pub fn color(&self, token: Token) -> Color {
        match token {
            Token::Bg => self.bg,
            Token::Panel => self.panel,
            Token::Sidebar => self.sidebar,
            Token::Raised => self.raised,
            Token::RaisedHover => self.raised_hover,
            Token::RaisedActive => self.raised_active,
            Token::Field => self.field,
            Token::Menu => self.menu,
            Token::Select => self.select,
            Token::Stripe => self.stripe,
            Token::Hover => self.hover,
            Token::Tint => self.tint,
            Token::Inset => self.inset,
            Token::Line => self.line,
            Token::Strong => self.strong,
            Token::Fg => self.fg,
            Token::Muted => self.muted,
            Token::Faint => self.faint,
            Token::Signal => self.signal,
            Token::OnSignal => self.on_signal,
            Token::SignalFg => self.signal_fg,
            Token::SignalDot => self.signal_dot,
            Token::SignalBg => self.signal_bg,
            Token::SignalLine => self.signal_line,
            Token::Wire => self.wire,
            Token::WireBg => self.wire_bg,
            Token::Script => self.script,
            Token::Warn => self.warn,
            Token::Err => self.err,
            Token::ErrBg => self.err_bg,
            Token::SwitchOff => self.switch_off,
            Token::Mark => self.mark,
            Token::MarkDim => self.mark_dim,
            Token::OnMark => self.on_mark,
            Token::Scroll => self.scroll,
            Token::ScrollHover => self.scroll_hover,
            Token::Scrim => self.scrim,
        }
    }

    /// Text in a token's colour.
    pub fn style(&self, token: Token) -> Style {
        Style::new().fg(self.color(token))
    }

    // The named combinations the widgets draw with. Hover has no place in a terminal
    // (D5), so the pairs of the CSS collapse to their resting state.

    /// The page: `bg-bg text-fg`.
    pub fn page(&self) -> Style {
        Style::new().fg(self.fg).bg(self.bg)
    }

    /// A panel (the sidebar, a card, a rule list): `bg-panel text-fg`.
    pub fn panel_style(&self) -> Style {
        Style::new().fg(self.fg).bg(self.panel)
    }

    /// The surface of a popup, a dialog, a toast: `bg-menu text-fg`.
    pub fn menu_style(&self) -> Style {
        Style::new().fg(self.fg).bg(self.menu)
    }

    pub fn text(&self) -> Style {
        Style::new().fg(self.fg)
    }

    /// `text-muted`: a second line, a description.
    pub fn muted_text(&self) -> Style {
        Style::new().fg(self.muted)
    }

    /// `text-faint`: captions, hints, placeholders, what steps back.
    pub fn dim_text(&self) -> Style {
        Style::new().fg(self.faint)
    }

    /// A row that is chosen: `bg-select`.
    pub fn selected_row(&self) -> Style {
        Style::new().fg(self.fg).bg(self.select)
    }

    /// Every other row of a striped table.
    pub fn stripe_row(&self) -> Style {
        Style::new().bg(self.stripe)
    }

    /// A border at rest (`border-line`), and `border-strong` for fields and buttons.
    pub fn border(&self) -> Style {
        Style::new().fg(self.line)
    }

    pub fn strong_border(&self) -> Style {
        Style::new().fg(self.strong)
    }

    /// The border of what has the focus: `focus:border-wire`.
    pub fn focused_border(&self) -> Style {
        Style::new().fg(self.wire)
    }

    /// A field: `bg-field text-fg`, the placeholder in faint.
    pub fn field_style(&self) -> Style {
        Style::new().fg(self.fg).bg(self.field)
    }

    pub fn placeholder(&self) -> Style {
        Style::new().fg(self.faint).bg(self.field)
    }

    /// A raised button at rest: `border-strong bg-raised text-fg`.
    pub fn button(&self) -> Style {
        Style::new().fg(self.fg).bg(self.raised)
    }

    /// The tag of a flow a rule touched and of the verb that is active: the only solid
    /// lime (`bg-signal text-on-signal font-semibold`).
    pub fn tag(&self) -> Style {
        Style::new()
            .fg(self.on_signal)
            .bg(self.signal)
            .add_modifier(Modifier::BOLD)
    }

    /// Something done or live: `text-signal-fg`.
    pub fn signal_text(&self) -> Style {
        Style::new().fg(self.signal_fg)
    }

    pub fn warn_text(&self) -> Style {
        Style::new().fg(self.warn)
    }

    pub fn err_text(&self) -> Style {
        Style::new().fg(self.err)
    }

    /// `statusColor` of the app's `widgets/status_color.rs`: 2xx in the signal colour,
    /// 3xx in wire, 4xx and 5xx called out in weight; nothing final yet (1xx, none) steps
    /// back.
    pub fn status(&self, status: Option<u16>) -> Style {
        match status_class(status) {
            StatusClass::Pending => self.dim_text(),
            StatusClass::Success => self.signal_text(),
            StatusClass::Redirect => Style::new().fg(self.wire),
            StatusClass::ClientError => self.warn_text().add_modifier(Modifier::BOLD),
            StatusClass::ServerError => self.err_text().add_modifier(Modifier::BOLD),
        }
    }

    /// The colour of each kind of rule that changes a flow (`rule_color` of the app's
    /// `views/flow_table.rs`): the mark of a row it touched and its chip. An exposed port
    /// only carries the flow, so it has none and marks nothing.
    pub fn rule_color(&self, tool: RuleTool) -> Option<Color> {
        match tool {
            RuleTool::Mock => Some(self.signal_fg),
            RuleTool::Redirect => Some(self.wire),
            RuleTool::Script => Some(self.script),
            RuleTool::Expose => None,
        }
    }

    /// `rule_color` by the tag the engine writes on a flow.
    pub fn tag_color(&self, tag: FlowTag) -> Option<Color> {
        self.rule_color(proxyboy_logic::tools::tool_of_tag(tag))
    }

    /// A rule's tag on a flow row: its tool's colour, or faint for a tag that marks
    /// nothing.
    pub fn rule_tag(&self, tool: RuleTool) -> Style {
        Style::new().fg(self.rule_color(tool).unwrap_or(self.faint))
    }
}

impl Token {
    pub const ALL: [Token; 37] = [
        Token::Bg,
        Token::Panel,
        Token::Sidebar,
        Token::Raised,
        Token::RaisedHover,
        Token::RaisedActive,
        Token::Field,
        Token::Menu,
        Token::Select,
        Token::Stripe,
        Token::Hover,
        Token::Tint,
        Token::Inset,
        Token::Line,
        Token::Strong,
        Token::Fg,
        Token::Muted,
        Token::Faint,
        Token::Signal,
        Token::OnSignal,
        Token::SignalFg,
        Token::SignalDot,
        Token::SignalBg,
        Token::SignalLine,
        Token::Wire,
        Token::WireBg,
        Token::Script,
        Token::Warn,
        Token::Err,
        Token::ErrBg,
        Token::SwitchOff,
        Token::Mark,
        Token::MarkDim,
        Token::OnMark,
        Token::Scroll,
        Token::ScrollHover,
        Token::Scrim,
    ];
}

/// The class of an HTTP status, as `statusColor` of ui.tsx sorts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusClass {
    /// Nothing final yet: 1xx, or no status.
    Pending,
    Success,
    Redirect,
    ClientError,
    ServerError,
}

pub fn status_class(status: Option<u16>) -> StatusClass {
    match status {
        None => StatusClass::Pending,
        Some(s) if s >= 500 => StatusClass::ServerError,
        Some(s) if s >= 400 => StatusClass::ClientError,
        Some(s) if s >= 300 => StatusClass::Redirect,
        Some(s) if s >= 200 => StatusClass::Success,
        Some(_) => StatusClass::Pending,
    }
}

/// The theme a choice names (`applyThemeChoice` without the painting).
pub fn theme_for_choice(choice: ThemeChoice, system_is_dark: bool) -> ThemeId {
    match choice {
        ThemeChoice::Theme(id) => id,
        ThemeChoice::System if system_is_dark => ThemeId::Dark,
        ThemeChoice::System => ThemeId::Light,
    }
}

/// `COLORTERM` is `truecolor` or `24bit`: the terminal takes 16 million colours.
pub fn terminal_has_truecolor() -> bool {
    has_truecolor(std::env::var("COLORTERM").ok().as_deref())
}

fn has_truecolor(colorterm: Option<&str>) -> bool {
    matches!(colorterm, Some("truecolor") | Some("24bit"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_builds_with_its_palette_colours() {
        for info in &THEMES {
            let t = Theme::of(info.id);
            let p = palette(info.id);
            assert_eq!(t.id, info.id);
            assert_eq!(t.fg, over(p.fg, p.bg));
            assert_eq!(t.signal, over(p.signal, p.bg));
            // Opaque tokens come through unchanged.
            assert_eq!(
                t.bg,
                Color::Rgb((p.bg >> 24) as u8, (p.bg >> 16) as u8, (p.bg >> 8) as u8)
            );
        }
    }

    #[test]
    fn translucent_tokens_are_composited_over_the_background() {
        // Dark: white at 5/255 over #0a0c0f is a hair lighter than the background.
        let t = Theme::dark();
        assert_eq!(t.stripe, Color::Rgb(0x0f, 0x11, 0x14));
        // Light: black at 5/255 over #f3f4f0 is a hair darker.
        let t = Theme::light();
        assert_eq!(t.stripe, Color::Rgb(0xee, 0xef, 0xeb));
    }

    #[test]
    fn the_signal_rule_nothing_else_is_lime() {
        for info in &THEMES {
            let t = Theme::of(info.id);
            for (name, style) in [
                ("selected_row", t.selected_row()),
                ("button", t.button()),
                ("focused_border", t.focused_border()),
                ("text", t.text()),
            ] {
                assert_ne!(style.fg, Some(t.signal), "{} {name} is lime", info.key);
                assert_ne!(style.bg, Some(t.signal), "{} {name} is lime", info.key);
            }
            assert_eq!(t.tag().bg, Some(t.signal));
        }
    }

    #[test]
    fn statuses_by_class() {
        assert_eq!(status_class(None), StatusClass::Pending);
        assert_eq!(status_class(Some(101)), StatusClass::Pending);
        assert_eq!(status_class(Some(200)), StatusClass::Success);
        assert_eq!(status_class(Some(204)), StatusClass::Success);
        assert_eq!(status_class(Some(301)), StatusClass::Redirect);
        assert_eq!(status_class(Some(404)), StatusClass::ClientError);
        assert_eq!(status_class(Some(499)), StatusClass::ClientError);
        assert_eq!(status_class(Some(500)), StatusClass::ServerError);
        assert_eq!(status_class(Some(503)), StatusClass::ServerError);
        let t = Theme::dark();
        assert_eq!(t.status(Some(200)).fg, Some(t.signal_fg));
        assert_eq!(t.status(Some(500)).fg, Some(t.err));
        assert!(t.status(Some(404)).add_modifier.contains(Modifier::BOLD));
        assert!(!t.status(Some(301)).add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn rule_colours_per_tool() {
        let t = Theme::dark();
        assert_eq!(t.rule_color(RuleTool::Mock), Some(t.signal_fg));
        assert_eq!(t.rule_color(RuleTool::Redirect), Some(t.wire));
        assert_eq!(t.rule_color(RuleTool::Script), Some(t.script));
        assert_eq!(t.rule_color(RuleTool::Expose), None);
        assert_eq!(t.tag_color(FlowTag::Script), Some(t.script));
    }

    #[test]
    fn the_system_choice_follows_the_terminal() {
        assert_eq!(theme_for_choice(ThemeChoice::System, true), ThemeId::Dark);
        assert_eq!(theme_for_choice(ThemeChoice::System, false), ThemeId::Light);
        assert_eq!(
            theme_for_choice(ThemeChoice::Theme(ThemeId::Tide), false),
            ThemeId::Tide
        );
        assert_eq!(
            Theme::for_choice(ThemeChoice::System, false).id,
            ThemeId::Light
        );
    }

    #[test]
    fn downgraded_themes_use_only_indexed_colours() {
        for info in &THEMES {
            let t = Theme::of(info.id).downgraded();
            for token in Token::ALL {
                assert!(
                    matches!(t.color(token), Color::Indexed(_)),
                    "{} {token:?} is not indexed",
                    info.key
                );
            }
        }
        // Black stays black; the dark theme's lime lands on a lime of the cube.
        assert_eq!(Theme::contrast().downgraded().bg, Color::Indexed(16));
        assert_eq!(Theme::dark().downgraded().signal, Color::Indexed(191));
    }

    #[test]
    fn truecolor_is_read_from_colorterm() {
        assert!(has_truecolor(Some("truecolor")));
        assert!(has_truecolor(Some("24bit")));
        assert!(!has_truecolor(Some("yes")));
        assert!(!has_truecolor(None));
    }
}
