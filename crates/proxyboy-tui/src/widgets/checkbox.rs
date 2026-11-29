//! `Checkbox` of `src/components/ui.tsx`, from
//! `crates/proxyboy-app/src/widgets/checkbox.rs`: a box with an optional text label;
//! Space or Enter on the focused one and a click on either toggle it. A ticked box is
//! `bg-signal text-on-signal` (the tick is Proxyboy acting), an empty one
//! `border-strong bg-field`.

use crossterm::event::Event;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{is_activate, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Debug, PartialEq)]
pub struct Checkbox {
    pub checked: bool,
    pub label: String,
    pub disabled: bool,
    pub focused: bool,
    hit: Hit,
}

pub fn checkbox(checked: bool, label: impl Into<String>) -> Checkbox {
    Checkbox {
        checked,
        label: label.into(),
        disabled: false,
        focused: false,
        hit: Hit::default(),
    }
}

impl Checkbox {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn width(&self) -> u16 {
        let label = if self.label.is_empty() {
            0
        } else {
            1 + width(&self.label)
        };
        (3 + label) as u16
    }

    pub fn line(&self, theme: &Theme, max: u16) -> Line<'static> {
        let dim = if self.disabled {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        let bracket = Style::new()
            .fg(if self.focused && !self.disabled {
                theme.wire
            } else if self.checked {
                theme.signal
            } else {
                theme.strong
            })
            .add_modifier(dim);
        let (mark, mark_style) = if self.checked {
            (
                "✓",
                Style::new()
                    .fg(theme.on_signal)
                    .bg(theme.signal)
                    .add_modifier(Modifier::BOLD | dim),
            )
        } else {
            (" ", Style::new().bg(theme.field).add_modifier(dim))
        };
        let mut spans = vec![
            Span::styled("[", bracket),
            Span::styled(mark, mark_style),
            Span::styled("]", bracket),
        ];
        if !self.label.is_empty() {
            let room = (max as usize).saturating_sub(4);
            spans.push(Span::styled(
                format!(" {}", truncate(&self.label, room)),
                theme.text().add_modifier(dim),
            ));
        }
        Line::from(spans)
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let area = super::cols(area, 0, self.width().min(area.width));
        self.hit.set(area);
        f.render_widget(Paragraph::new(self.line(theme, area.width)), area);
    }

    /// `Changed` when it was toggled; `checked` holds the new value.
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if self.disabled {
            return None;
        }
        let toggled =
            self.hit.clicked(event) || key(event).is_some_and(|k| self.focused && is_activate(k));
        if !toggled {
            return None;
        }
        self.checked = !self.checked;
        Some(WidgetEvent::Changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};
    use crossterm::event::KeyCode;

    #[test]
    fn checkboxes_in_every_state() {
        let t = theme();
        let out = render(30, 5, |f| {
            let boxes = [
                checkbox(true, "Follow new flows"),
                checkbox(false, "Show requests"),
                checkbox(false, "Only paired devices may use it").focused(true),
                checkbox(true, "Disabled").disabled(true),
                checkbox(false, "Disabled off").disabled(true),
            ];
            for (i, b) in boxes.iter().enumerate() {
                b.draw(f, Rect::new(0, i as u16, 24, 1), &t);
            }
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn space_and_a_click_toggle_it() {
        let t = theme();
        let mut b = checkbox(false, "Follow").focused(true);
        assert_eq!(
            b.handle(&press(KeyCode::Char(' '))),
            Some(WidgetEvent::Changed)
        );
        assert!(b.checked);
        render(20, 1, |f| b.draw(f, Rect::new(0, 0, 20, 1), &t));
        assert_eq!(b.handle(&click_at(5, 0)), Some(WidgetEvent::Changed));
        assert!(!b.checked);
        assert_eq!(b.handle(&click_at(15, 0)), None);
    }
}
