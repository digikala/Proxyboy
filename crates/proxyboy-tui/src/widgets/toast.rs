//! The toast of `src/App.tsx`, from `crates/proxyboy-app/src/widgets/toast.rs`: one
//! line at a fixed spot near the bottom, over everything (`fixed bottom-12 left-1/2 z-50
//! max-w-[80%] -translate-x-1/2 rounded-lg border border-strong bg-menu px-3.5 py-2
//! text-[12px]`). `Ui.toast` holds the text and its 2600 ms timer (ui.ts `showToast`);
//! the frame draws this last, after any popup, while it is set. It takes no input.

use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

use super::{truncate, width};
use crate::theme::Theme;

/// `bottom-12`: the box's last row sits this many rows above the bottom of the frame,
/// clear of the status bar.
const BOTTOM: u16 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub message: String,
}

pub fn toast(message: impl Into<String>) -> Toast {
    Toast {
        message: message.into(),
    }
}

impl Toast {
    /// Where the box goes in `area` (the whole frame): centred, three rows (border,
    /// text, border), as wide as the text and its padding but at most 80% of the frame.
    pub fn rect(&self, area: Rect) -> Rect {
        let max = (area.width as u32 * 8 / 10) as u16;
        // A column of padding each side inside the border (`px-3.5`).
        let wanted = (width(&self.message) as u16).saturating_add(4);
        let w = wanted.min(max).min(area.width);
        let h = 3.min(area.height);
        let x = area.x + (area.width - w) / 2;
        let y = area.bottom().saturating_sub(h + BOTTOM).max(area.y);
        Rect::new(x, y, w, h)
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let rect = self.rect(area);
        if rect.width < 5 || rect.height < 3 {
            return;
        }
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.strong_border().bg(theme.menu))
            .style(theme.menu_style());
        let inner = block.inner(rect);
        let room = inner.width.saturating_sub(2) as usize;
        f.render_widget(Clear, rect);
        f.render_widget(
            Paragraph::new(Span::raw(format!(" {} ", truncate(&self.message, room)))).block(block),
            rect,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};
    use ratatui::widgets::Paragraph;

    #[test]
    fn a_toast_over_the_page_near_the_bottom() {
        let t = theme();
        let out = render(60, 8, |f| {
            f.render_widget(
                Paragraph::new(
                    "flows flows flows flows flows flows flows flows flows ff\n".repeat(8),
                ),
                f.area(),
            );
            toast("Copied the URL").draw(f, f.area(), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_long_toast_is_clipped_to_four_fifths() {
        let t = theme();
        let out = render(40, 6, |f| {
            toast("Could not reach the proxy engine: connection refused").draw(f, f.area(), &t);
        });
        insta::assert_snapshot!(out);
        let rect = toast("x".repeat(100)).rect(Rect::new(0, 0, 40, 6));
        assert_eq!(rect, Rect::new(4, 1, 32, 3));
    }
}
