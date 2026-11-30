//! `ScriptReference` of `crates/reroute-app/src/screens/script/reference.rs`
//! (ScriptReference.tsx): the rail of Scripting, what a script gets to change and what it
//! cannot do.
//!
//! The app's rail is not focusable; here it is a Tab stop of the scaffold's rail so the
//! keyboard can scroll it where it does not fit (under the editor at 80 columns). The
//! disc of the limits is `·` (ARCHITECTURE.md D7).

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::theme::Theme;
use crate::widgets::{truncate, wrap};

const API: [(&str, &str); 4] = [
    (
        "request",
        "method · scheme · host · port · path · headers · queries · body",
    ),
    ("response", "statusCode · headers · body · bodyFilePath"),
    (
        "reroute.store",
        "get · set (ttl) · update · increment · delete · keys · clear: kept between calls, shared by all scripts, survives restarts",
    ),
    (
        "context.sharedState",
        "deprecated: now kept in the store under shared. keys; use reroute.store",
    ),
];

const LIMITS: [&str; 5] = [
    "No network, timers, imports or files.",
    "A call is stopped after 5 seconds.",
    "Bodies over 20 MB skip the script.",
    "A script that fails leaves the flow unchanged.",
    "Mocked responses are not passed through onResponse.",
];

/// The rail's lines at `width`: the captions, a card per object (`rounded-lg border`,
/// the name semibold over its fields in muted), and the limits with a hanging indent.
fn lines(width: u16, focused: bool, theme: &Theme) -> Vec<Line<'static>> {
    let w = width as usize;
    let caption_style = if focused {
        theme.focused_border()
    } else {
        theme.dim_text()
    };
    let caption = |text: &str| {
        Line::from(Span::styled(
            truncate(&text.to_uppercase(), w),
            caption_style,
        ))
    };
    let border = theme.border();
    let mut out = vec![caption("What a script can change")];
    // `px-3`: a column of air inside the border either side.
    let inner = w.saturating_sub(4);
    for (object, fields) in API {
        out.push(Line::from(Span::styled(
            format!("╭{}╮", "─".repeat(w.saturating_sub(2))),
            border,
        )));
        let body = std::iter::once((
            truncate(object, inner),
            theme.text().add_modifier(Modifier::BOLD),
        ))
        .chain(
            wrap(fields, inner.max(1))
                .into_iter()
                .map(|line| (line, theme.muted_text())),
        );
        for (text, style) in body {
            let pad = inner.saturating_sub(crate::widgets::width(&text));
            out.push(Line::from(vec![
                Span::styled("│ ", border),
                Span::styled(text, style),
                Span::raw(" ".repeat(pad)),
                Span::styled(" │", border),
            ]));
        }
        out.push(Line::from(Span::styled(
            format!("╰{}╯", "─".repeat(w.saturating_sub(2))),
            border,
        )));
    }
    out.push(Line::default());
    out.push(caption("Limits"));
    // `pl-4`: the disc in the padding, the text after it.
    let room = w.saturating_sub(2).max(1);
    for limit in LIMITS {
        for (i, line) in wrap(limit, room).into_iter().enumerate() {
            let lead = if i == 0 { "· " } else { "  " };
            out.push(Line::from(vec![
                Span::styled(lead, theme.muted_text()),
                Span::styled(line, theme.muted_text()),
            ]));
        }
    }
    out
}

/// The rows the rail takes at `width`.
pub fn height(width: u16) -> u16 {
    lines(width, false, &Theme::dark()).len() as u16
}

/// Draws the rail in `area` with its first `skip` rows scrolled away.
pub fn draw(f: &mut Frame, area: Rect, skip: u16, focused: bool, theme: &Theme) {
    let shown: Vec<Line> = lines(area.width, focused, theme)
        .into_iter()
        .skip(skip as usize)
        .take(area.height as usize)
        .collect();
    f.render_widget(Paragraph::new(shown).style(Style::new()), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};

    #[test]
    fn the_reference_at_the_rails_width() {
        let t = theme();
        let out = render(30, height(30), |f| draw(f, f.area(), 0, false, &t));
        assert!(out.contains("WHAT A SCRIPT CAN CHANGE"));
        assert!(out.contains("reroute.store"));
        assert!(out.contains("context.sharedState"));
        assert!(out.contains("· Mocked responses are not"));
        assert!(out.contains("  passed through onResponse."));
        // Scrolled: the first rows are gone.
        let out = render(30, 4, |f| draw(f, f.area(), 2, false, &t));
        assert!(!out.contains("WHAT A SCRIPT"));
        assert!(out.contains("method"));
    }
}
