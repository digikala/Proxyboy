//! `FilterChip` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/filter_chip.rs`: a toggle in a row of filters,
//! inverted while on (`border-fg bg-fg font-semibold text-bg`), else `border-strong
//! text-muted`. One row: `[2xx]`, the brackets wire while focused.

use crossterm::event::Event;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{cols, is_activate, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Debug, PartialEq)]
pub struct FilterChip {
    pub label: String,
    pub active: bool,
    pub focused: bool,
    /// The app's `title`, for the hint bar.
    pub title: Option<String>,
    hit: Hit,
}

pub fn filter_chip(active: bool, label: impl Into<String>) -> FilterChip {
    FilterChip {
        label: label.into(),
        active,
        focused: false,
        title: None,
        hit: Hit::default(),
    }
}

impl FilterChip {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn width(&self) -> u16 {
        (2 + width(&self.label)) as u16
    }

    pub fn line(&self, theme: &Theme, max: u16) -> Line<'static> {
        let border = if self.focused {
            theme.wire
        } else if self.active {
            theme.fg
        } else {
            theme.strong
        };
        let (bracket, label) = if self.active {
            (
                Style::new().fg(border).bg(theme.fg),
                Style::new()
                    .fg(theme.bg)
                    .bg(theme.fg)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            (Style::new().fg(border), theme.muted_text())
        };
        let room = (max as usize).saturating_sub(2);
        Line::from(vec![
            Span::styled("[", bracket),
            Span::styled(truncate(&self.label, room), label),
            Span::styled("]", bracket),
        ])
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let area = cols(area, 0, self.width().min(area.width));
        self.hit.set(area);
        f.render_widget(Paragraph::new(self.line(theme, area.width)), area);
    }

    /// `Changed` when it was toggled; `active` holds the new state.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        let toggled =
            self.hit.clicked(event) || key(event).is_some_and(|k| self.focused && is_activate(k));
        if !toggled {
            return None;
        }
        self.active = !self.active;
        Some(WidgetEvent::Changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{press, render, theme};
    use crossterm::event::KeyCode;

    #[test]
    fn chips_on_off_and_focused() {
        let t = theme();
        let out = render(20, 1, |f| {
            filter_chip(true, "2xx").draw(f, Rect::new(0, 0, 5, 1), &t);
            filter_chip(false, "4xx").draw(f, Rect::new(6, 0, 5, 1), &t);
            filter_chip(false, "5xx")
                .focused(true)
                .draw(f, Rect::new(12, 0, 5, 1), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn enter_toggles_the_focused_chip() {
        let mut chip = filter_chip(false, "2xx");
        assert_eq!(chip.handle(&press(KeyCode::Enter)), None);
        chip.focused = true;
        assert_eq!(
            chip.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Changed)
        );
        assert!(chip.active);
    }
}
