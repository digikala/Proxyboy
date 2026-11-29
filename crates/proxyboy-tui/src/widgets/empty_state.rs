//! `EmptyState` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/empty_state.rs`: `flex h-full items-center
//! justify-center p-6 text-center text-faint`. The text sits in the middle of the area,
//! wrapped when the area is narrow (the one place a widget wraps).

use ratatui::layout::{Alignment, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{truncate, wrap};
use crate::theme::Theme;

pub fn draw(f: &mut Frame, area: Rect, text: &str, theme: &Theme) {
    if area.width < 3 || area.height == 0 {
        return;
    }
    // `p-6`: a column of air each side, as far as the room allows.
    let inner = Rect::new(area.x + 1, area.y, area.width - 2, area.height);
    let room = inner.width as usize;
    let mut lines = wrap(text, room);
    lines.truncate(inner.height as usize);
    let count = lines.len() as u16;
    let top = inner.y + (inner.height - count) / 2;
    let lines: Vec<Line> = lines
        .into_iter()
        .map(|line| Line::from(truncate(&line, room)))
        .collect();
    let paragraph = Paragraph::new(lines)
        .style(theme.dim_text())
        .alignment(Alignment::Center);
    f.render_widget(paragraph, Rect::new(inner.x, top, inner.width, count));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};

    #[test]
    fn the_text_sits_in_the_middle() {
        let t = theme();
        let out = render(40, 5, |f| {
            draw(
                f,
                Rect::new(0, 0, 40, 5),
                "No flows yet. Point an app at the proxy.",
                &t,
            );
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn narrow_areas_wrap() {
        let t = theme();
        let out = render(20, 5, |f| {
            draw(
                f,
                Rect::new(0, 0, 20, 5),
                "No flows yet. Point an app at the proxy.",
                &t,
            );
        });
        insta::assert_snapshot!(out);
    }
}
