//! `TextInput` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/text_input.rs`. The single-line input is
//! `widgets::field` (tui-input). The multi-line editor (mock body, script, diff sides,
//! settings text) is WP12 on `tui-textarea-2` (ARCHITECTURE.md D9); until it lands this
//! shows text read-only, so the screens that need an editor can lay themselves out.

use ratatui::layout::Rect;
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::theme::Theme;

/// A stand-in for the editor: the text, scrolled by line, not editable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInput {
    pub text: String,
    pub scroll: u16,
    pub focused: bool,
}

impl TextInput {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            scroll: 0,
            focused: false,
        }
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let border = if self.focused {
            theme.focused_border()
        } else {
            theme.strong_border()
        };
        let block = Block::new()
            .borders(Borders::ALL)
            .border_style(border)
            .style(theme.field_style());
        f.render_widget(
            Paragraph::new(self.text.as_str())
                .block(block)
                .scroll((self.scroll, 0)),
            area,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};

    #[test]
    fn the_stand_in_shows_the_text() {
        let t = theme();
        let input = TextInput::new("{\n  \"ok\": true\n}");
        let out = render(20, 5, |f| input.draw(f, Rect::new(0, 0, 20, 5), &t));
        insta::assert_snapshot!(out);
    }
}
