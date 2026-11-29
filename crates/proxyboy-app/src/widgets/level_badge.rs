//! `LevelBadge` and `LEVEL_TEXT` of `src/components/ui.tsx`: what came off the wire, by
//! trace level.

use gpui::{div, px, Div, FontWeight, Hsla, ParentElement as _, Styled as _};
use proxyboy_core::TraceLevel;

use crate::assets;
use crate::theme::Tokens;

/// Text colour of a trace line by its level: `debug` muted, `info` fg, `warn` warn,
/// `error` err.
pub fn level_color(level: TraceLevel, t: &Tokens) -> Hsla {
    match level {
        TraceLevel::Debug => t.muted,
        TraceLevel::Info => t.fg,
        TraceLevel::Warn => t.warn,
        TraceLevel::Error => t.err,
    }
}

/// The level's name as the engine writes it.
pub fn level_name(level: TraceLevel) -> &'static str {
    match level {
        TraceLevel::Debug => "debug",
        TraceLevel::Info => "info",
        TraceLevel::Warn => "warn",
        TraceLevel::Error => "error",
    }
}

/// `font-mono text-[12px] font-semibold`, in the level's colour.
pub fn level_badge(level: TraceLevel, t: &Tokens) -> Div {
    div()
        .font_family(assets::MONO)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(level_color(level, t))
        .child(level_name(level))
}
