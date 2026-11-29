//! `Card` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/card.rs`:
//! `rounded-lg border border-line bg-panel`. A rounded box in the line colour on the
//! panel surface; `draw` gives back the room inside it.

use ratatui::layout::Rect;
use ratatui::widgets::{Block, BorderType, Borders};
use ratatui::Frame;

use super::truncate;
use crate::theme::Theme;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub title: Option<String>,
}

pub fn card() -> Card {
    Card::default()
}

impl Card {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The block, for a view that lays its own content inside.
    pub fn block(&self, theme: &Theme, width: u16) -> Block<'static> {
        let mut block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.border())
            .style(theme.panel_style());
        if let Some(title) = &self.title {
            let room = (width as usize).saturating_sub(4);
            block = block.title(format!(" {} ", truncate(title, room)));
        }
        block
    }

    /// Draws the card and returns the area inside its border.
    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let block = self.block(theme, area.width);
        let inner = block.inner(area);
        f.render_widget(block, area);
        inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{render, theme};
    use ratatui::widgets::Paragraph;

    #[test]
    fn a_card_with_a_title_and_one_without() {
        let t = theme();
        let out = render(40, 4, |f| {
            let inner = card()
                .title("Live rules")
                .draw(f, Rect::new(0, 0, 20, 4), &t);
            f.render_widget(Paragraph::new("inside"), inner);
            card().draw(f, Rect::new(21, 0, 19, 4), &t);
        });
        insta::assert_snapshot!(out);
    }
}
