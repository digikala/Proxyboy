//! `Button` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/button.rs`,
//! and the row of buttons a dialog's footer and a screen's actions hold.
//!
//! A button is one row: `[ Label ]`, with a key hint after the label when it has one
//! (`[ New  Ctrl+N ]`). The brackets stand for the border (`border-strong`, or
//! `border-signal-line` for the Signal variant) and turn wire while the button has the
//! focus. Enter or Space presses the focused button, a click presses any.

use crossterm::event::{Event, KeyCode};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::kbd::kbd;
use super::{cols, is_activate, key, truncate, width, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Raised,
    Ghost,
    /// The outline of something done or live, not a call to action.
    Signal,
    Danger,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub label: String,
    /// A key hint beside the label, written the Mac way (`⌘N`); shown as `Ctrl+N`.
    pub hint: Option<String>,
    pub variant: ButtonVariant,
    pub disabled: bool,
    /// `aria-pressed`, for a button that stays on.
    pub pressed: bool,
    pub focused: bool,
    hit: Hit,
}

pub fn button(label: impl Into<String>) -> Button {
    Button {
        label: label.into(),
        hint: None,
        variant: ButtonVariant::default(),
        disabled: false,
        pressed: false,
        focused: false,
        hit: Hit::default(),
    }
}

impl Button {
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// The columns the button takes: brackets, padding, label and hint.
    pub fn width(&self) -> u16 {
        let hint = self.hint.as_deref().map_or(0, |h| 2 + width(&kbd(h)));
        (4 + width(&self.label) + hint) as u16
    }

    /// The button as a line, clipped to `max` columns.
    pub fn line(&self, theme: &Theme, max: u16) -> Line<'static> {
        let max = max as usize;
        let (border, text, bg) = match self.variant {
            ButtonVariant::Raised => (theme.strong, theme.fg, Some(theme.raised)),
            ButtonVariant::Ghost => (theme.strong, theme.muted, None),
            ButtonVariant::Signal => (theme.signal_line, theme.signal_fg, None),
            ButtonVariant::Danger => (theme.strong, theme.err, None),
        };
        let bg = if self.pressed { Some(theme.select) } else { bg };
        let border = if self.focused && !self.disabled {
            theme.wire
        } else {
            border
        };
        let with_bg = |style: Style| match bg {
            Some(bg) => style.bg(bg),
            None => style,
        };
        let mut label = with_bg(Style::new().fg(text));
        if self.variant == ButtonVariant::Signal || self.pressed {
            label = label.add_modifier(Modifier::BOLD);
        }
        let dim = if self.disabled {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        let mut spans = vec![
            Span::styled("[", with_bg(Style::new().fg(border)).add_modifier(dim)),
            Span::styled(" ", with_bg(Style::new()).add_modifier(dim)),
        ];
        // Short of room the hint goes first, so the label keeps what there is.
        let hint = self
            .hint
            .as_deref()
            .map(kbd)
            .filter(|_| max >= self.width() as usize);
        let hint_width = hint.as_deref().map_or(0, |h| 2 + width(h));
        let room = max.saturating_sub(4 + hint_width);
        spans.push(Span::styled(
            truncate(&self.label, room),
            label.add_modifier(dim),
        ));
        if let Some(hint) = hint {
            spans.push(Span::styled(
                format!("  {hint}"),
                with_bg(Style::new().fg(theme.faint)).add_modifier(dim),
            ));
        }
        spans.push(Span::styled(" ", with_bg(Style::new()).add_modifier(dim)));
        spans.push(Span::styled(
            "]",
            with_bg(Style::new().fg(border)).add_modifier(dim),
        ));
        Line::from(spans)
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let area = cols(area, 0, self.width().min(area.width));
        self.hit.set(area);
        f.render_widget(Paragraph::new(self.line(theme, area.width)), area);
    }

    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if self.disabled {
            return None;
        }
        if self.hit.clicked(event) {
            return Some(WidgetEvent::Pressed);
        }
        let key = key(event)?;
        (self.focused && is_activate(key)).then_some(WidgetEvent::Pressed)
    }
}

/// Buttons side by side, one of them focused; Left, Right, Tab and Shift+Tab move the
/// focus along the row (Tab wraps, as in a dialog). `Selected(i)` says which was
/// pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonRow {
    pub buttons: Vec<Button>,
    pub focused: Option<usize>,
    /// Pushed to the right edge, as a dialog's footer is.
    pub right_aligned: bool,
    pub gap: u16,
}

impl ButtonRow {
    pub fn new(buttons: Vec<Button>) -> Self {
        Self {
            buttons,
            focused: None,
            right_aligned: false,
            gap: 1,
        }
    }

    pub fn right_aligned(mut self, right: bool) -> Self {
        self.right_aligned = right;
        self
    }

    pub fn focus(mut self, index: Option<usize>) -> Self {
        self.set_focus(index);
        self
    }

    pub fn set_focus(&mut self, index: Option<usize>) {
        self.focused = index.filter(|i| *i < self.buttons.len());
        for (i, button) in self.buttons.iter_mut().enumerate() {
            button.focused = self.focused == Some(i);
        }
    }

    pub fn width(&self) -> u16 {
        let gaps = self.gap * self.buttons.len().saturating_sub(1) as u16;
        self.buttons.iter().map(Button::width).sum::<u16>() + gaps
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let total = self.width();
        let mut x = if self.right_aligned {
            area.width.saturating_sub(total)
        } else {
            0
        };
        for button in &self.buttons {
            let slot = cols(area, x, button.width());
            if slot.width == 0 {
                break;
            }
            button.draw(f, slot, theme);
            x = x.saturating_add(button.width() + self.gap);
        }
    }

    /// The focus moved by `delta` among the enabled buttons, wrapping.
    fn step(&mut self, forward: bool) {
        let count = self.buttons.len();
        if count == 0 || self.buttons.iter().all(|b| b.disabled) {
            return;
        }
        let mut at = self.focused.unwrap_or(if forward { count - 1 } else { 0 });
        loop {
            at = if forward {
                (at + 1) % count
            } else {
                (at + count - 1) % count
            };
            if !self.buttons[at].disabled {
                break;
            }
        }
        self.set_focus(Some(at));
    }

    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        for (i, button) in self.buttons.iter_mut().enumerate() {
            if button.handle(event) == Some(WidgetEvent::Pressed) {
                return Some(WidgetEvent::Selected(i));
            }
        }
        let key = key(event)?;
        match key.code {
            KeyCode::Right | KeyCode::Tab => {
                self.step(true);
                Some(WidgetEvent::Changed)
            }
            KeyCode::Left | KeyCode::BackTab => {
                self.step(false);
                Some(WidgetEvent::Changed)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};

    #[test]
    fn buttons_in_every_variant_and_state() {
        let t = theme();
        let out = render(60, 7, |f| {
            let rows = [
                button("Raised"),
                button("Ghost").variant(ButtonVariant::Ghost),
                button("Signal").variant(ButtonVariant::Signal),
                button("Danger").variant(ButtonVariant::Danger),
                button("Disabled").disabled(true),
                button("New").hint("⌘N").focused(true),
                button("A label that is far too long for the room it has"),
            ];
            for (i, b) in rows.iter().enumerate() {
                b.draw(f, Rect::new(0, i as u16, 24, 1), &t);
            }
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn short_of_room_the_hint_goes_first() {
        let t = theme();
        let b = button("New").hint("⌘N");
        let out = render(16, 2, |f| {
            b.draw(f, Rect::new(0, 0, 16, 1), &t);
            b.draw(f, Rect::new(0, 1, 9, 1), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn a_button_row_pushed_right() {
        let t = theme();
        let row = ButtonRow::new(vec![
            button("Open another").variant(ButtonVariant::Ghost),
            button("Close"),
        ])
        .right_aligned(true)
        .focus(Some(1));
        let out = render(40, 1, |f| row.draw(f, Rect::new(0, 0, 40, 1), &t));
        insta::assert_snapshot!(out);
    }

    #[test]
    fn enter_presses_the_focused_button_and_a_click_any() {
        let t = theme();
        let mut b = button("Close");
        assert_eq!(b.handle(&press(KeyCode::Enter)), None);
        b.focused = true;
        assert_eq!(b.handle(&press(KeyCode::Enter)), Some(WidgetEvent::Pressed));
        assert_eq!(
            b.handle(&press(KeyCode::Char(' '))),
            Some(WidgetEvent::Pressed)
        );
        b.focused = false;
        render(20, 1, |f| b.draw(f, Rect::new(2, 0, 18, 1), &t));
        assert_eq!(b.handle(&click_at(3, 0)), Some(WidgetEvent::Pressed));
        assert_eq!(b.handle(&click_at(15, 0)), None);
        b.disabled = true;
        assert_eq!(b.handle(&click_at(3, 0)), None);
    }

    #[test]
    fn the_row_moves_the_focus_and_skips_disabled_buttons() {
        let mut row = ButtonRow::new(vec![button("A"), button("B").disabled(true), button("C")]);
        assert_eq!(row.handle(&press(KeyCode::Tab)), Some(WidgetEvent::Changed));
        assert_eq!(row.focused, Some(0));
        row.handle(&press(KeyCode::Right));
        assert_eq!(row.focused, Some(2));
        row.handle(&press(KeyCode::Right));
        assert_eq!(row.focused, Some(0));
        row.handle(&press(KeyCode::BackTab));
        assert_eq!(row.focused, Some(2));
        assert_eq!(
            row.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Selected(2))
        );
    }
}
