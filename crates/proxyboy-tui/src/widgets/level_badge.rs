//! `LevelBadge` and `LEVEL_TEXT` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/level_badge.rs`: what came off the wire, by trace
//! level.

use proxyboy_core::TraceLevel;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use crate::theme::Theme;

/// Text colour of a trace line by its level: `debug` muted, `info` fg, `warn` warn,
/// `error` err.
pub fn level_color(level: TraceLevel, theme: &Theme) -> Color {
    match level {
        TraceLevel::Debug => theme.muted,
        TraceLevel::Info => theme.fg,
        TraceLevel::Warn => theme.warn,
        TraceLevel::Error => theme.err,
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
pub fn level_badge(level: TraceLevel, theme: &Theme) -> Span<'static> {
    Span::styled(
        level_name(level),
        Style::new()
            .fg(level_color(level, theme))
            .add_modifier(Modifier::BOLD),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};
    use ratatui::layout::Rect;
    use ratatui::text::Line;
    use ratatui::widgets::Paragraph;

    #[test]
    fn the_four_levels() {
        let t = theme();
        let out = render(24, 1, |f| {
            let line = Line::from(vec![
                level_badge(TraceLevel::Debug, &t),
                " ".into(),
                level_badge(TraceLevel::Info, &t),
                " ".into(),
                level_badge(TraceLevel::Warn, &t),
                " ".into(),
                level_badge(TraceLevel::Error, &t),
            ]);
            f.render_widget(Paragraph::new(line), Rect::new(0, 0, 24, 1));
        });
        assert_eq!(level_color(TraceLevel::Error, &t), t.err);
        insta::assert_snapshot!(out);
    }
}
