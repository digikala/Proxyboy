//! The `title` attribute of the web UI, from `crates/proxyboy-app/src/widgets/tooltip.rs`.
//! There is no hover in a terminal (ARCHITECTURE.md D5), so there is no tooltip: what
//! the app shows under the pointer becomes a one-line hint the status bar shows for the
//! control that has the focus. `hint` is that line, in faint, clipped to the room.

use ratatui::text::Line;

use super::truncate;
use crate::theme::Theme;

pub fn hint(text: &str, max: u16, theme: &Theme) -> Line<'static> {
    Line::styled(truncate(text, max as usize), theme.dim_text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};
    use ratatui::layout::Rect;
    use ratatui::widgets::Paragraph;

    #[test]
    fn a_hint_is_one_faint_line() {
        let t = theme();
        let out = render(30, 1, |f| {
            f.render_widget(
                Paragraph::new(hint(
                    "Only paired devices may use it (everyone else gets a 403)",
                    30,
                    &t,
                )),
                Rect::new(0, 0, 30, 1),
            );
        });
        insta::assert_snapshot!(out);
    }
}
