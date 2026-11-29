//! `Caption` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/caption.rs`:
//! section label and column header, small, mono, uppercase, faint. The tracking of the
//! CSS has no counterpart in a terminal.

use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::truncate;
use crate::theme::Theme;

/// A caption; the text is shown upper-cased, as `uppercase` does.
pub fn caption(text: &str, theme: &Theme) -> Span<'static> {
    Span::styled(text.to_uppercase(), theme.dim_text())
}

/// One line, clipped with `…` when it does not fit (`className="truncate"`).
pub fn draw(f: &mut Frame, area: Rect, text: &str, theme: &Theme) {
    let text = truncate(&text.to_uppercase(), area.width as usize);
    f.render_widget(Paragraph::new(Span::styled(text, theme.dim_text())), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};

    #[test]
    fn captions_upper_cased_and_clipped() {
        let t = theme();
        let out = render(24, 2, |f| {
            draw(f, Rect::new(0, 0, 24, 1), "Live rules", &t);
            draw(
                f,
                Rect::new(0, 1, 16, 1),
                "Paired devices and their hosts",
                &t,
            );
        });
        insta::assert_snapshot!(out);
    }
}
