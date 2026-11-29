//! The single-line input, on `tui-input` (ARCHITECTURE.md D9), with what `Field` of
//! `src/components/ui.tsx` (`crates/proxyboy-app/src/widgets/field.rs`) puts around a
//! control: its label above it and a hint below. The input itself is the app's
//! `text_input` in its one-line form (`fieldClass`: `border-strong bg-field text-fg`,
//! `focus:border-wire`, the placeholder in faint, `disabled:opacity-50`).
//!
//! Without a border the input is one row on the field surface, and the focus shows as
//! the label in wire and the cursor; `bordered` boxes it in three rows, the border wire
//! while focused. The terminal's cursor is placed in the text while the field has the
//! focus. Keys are tui-input's (Left, Right, Home, End, Backspace, Delete, Ctrl+A, Ctrl+E,
//! Ctrl+W, Ctrl+U, Ctrl+K, Alt+Backspace …); Enter answers `Submitted`, Escape
//! `Cancelled` (the owner leaves the field, D5), a bracketed paste goes in on one line.
//!
//! A click on the label or the input answers `Pressed`, so the owner can give the field
//! the focus, as a click on a `<label>` reaches its control; on a focused field it also
//! moves the cursor to the column clicked.

use crossterm::event::{Event, KeyCode};
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use tui_input::backend::crossterm::EventHandler as _;
use tui_input::{Input, InputRequest};
use unicode_width::UnicodeWidthChar as _;

use super::{click, key, rows, truncate, Hit, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Debug, Default)]
pub struct Field {
    /// The label above the input; empty for a bare input (the command bar, find).
    pub label: String,
    /// `text-faint` under the input.
    pub hint: Option<String>,
    pub placeholder: String,
    pub input: Input,
    pub bordered: bool,
    pub disabled: bool,
    pub focused: bool,
    /// The label's row and the input's, for clicks.
    hit: Hit,
    /// The input's text area, for placing the cursor on a click.
    text_area: Hit,
    /// Where the text was scrolled to at the last draw, in columns.
    scroll: std::cell::Cell<usize>,
}

pub fn field(label: impl Into<String>) -> Field {
    Field {
        label: label.into(),
        ..Field::default()
    }
}

impl Field {
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.input = Input::new(value.into());
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn text(&self) -> &str {
        self.input.value()
    }

    /// Replaces the text, the cursor at its end (a suggestion taken, a draft loaded).
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.input = Input::new(text.into());
    }

    /// The rows the field takes: label, input, hint.
    pub fn height(&self) -> u16 {
        let label = u16::from(!self.label.is_empty());
        let input = if self.bordered { 3 } else { 1 };
        let hint = u16::from(self.hint.is_some());
        label + input + hint
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let dim = if self.disabled {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        let focused = self.focused && !self.disabled;
        let mut y = 0;
        if !self.label.is_empty() {
            let style = if focused {
                theme.focused_border()
            } else {
                theme.muted_text()
            };
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate(&self.label, area.width as usize),
                    style.add_modifier(dim),
                )),
                rows(area, 0, 1),
            );
            y += 1;
        }
        let input_rows = if self.bordered { 3 } else { 1 };
        let input_area = rows(area, y, input_rows);
        self.hit.set(rows(area, 0, y + input_rows));
        f.buffer_mut()
            .set_style(input_area, theme.field_style().add_modifier(dim));
        let text_area = if self.bordered {
            let border = if focused {
                theme.focused_border()
            } else {
                theme.strong_border()
            };
            let block = Block::new()
                .borders(Borders::ALL)
                .border_style(border.add_modifier(dim))
                .style(theme.field_style());
            let inner = block.inner(input_area);
            f.render_widget(block, input_area);
            inner
        } else {
            input_area
        };
        // `px-2`, a column of air before the text.
        let text_area = Rect::new(
            text_area.x.saturating_add(1).min(text_area.right()),
            text_area.y,
            text_area.width.saturating_sub(1),
            text_area.height.min(1),
        );
        self.text_area.set(text_area);
        let room = text_area.width as usize;
        // One column for the cursor past the last character.
        // A field without the focus shows its start, as a blurred `<input>` does.
        let scroll = if focused {
            self.input.visual_scroll(room.saturating_sub(1))
        } else {
            0
        };
        self.scroll.set(scroll);
        let line = if self.input.value().is_empty() {
            Line::from(Span::styled(
                truncate(&self.placeholder, room),
                theme.placeholder().add_modifier(dim),
            ))
        } else {
            // Clipped with `…` at rest (D7); scrolled to the cursor while editing.
            let text = if focused {
                slice(self.input.value(), scroll, room)
            } else {
                truncate(self.input.value(), room)
            };
            Line::from(Span::styled(text, theme.field_style().add_modifier(dim)))
        };
        f.render_widget(Paragraph::new(line), text_area);
        if focused && text_area.width > 0 && text_area.height > 0 {
            let x = (self.input.visual_cursor() - scroll).min(room.saturating_sub(1));
            f.set_cursor_position(Position::new(text_area.x + x as u16, text_area.y));
        }
        if let Some(hint) = &self.hint {
            f.render_widget(
                Paragraph::new(Span::styled(
                    truncate(hint, area.width as usize),
                    theme.dim_text().add_modifier(dim),
                )),
                rows(area, y + input_rows, 1),
            );
        }
    }

    /// `Changed` when the text changed, `Submitted` on Enter, `Cancelled` on Escape,
    /// `Pressed` on a click on it. Keys reach it only while it is focused; the owner
    /// gives a focused field every key it does not take itself (Tab, the global keys).
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if self.disabled {
            return None;
        }
        if let Some(at) = click(event) {
            if !self.hit.contains(at) {
                return None;
            }
            if self.focused && self.text_area.contains(at) {
                let column = (at.x - self.text_area.get().x) as usize + self.scroll.get();
                self.input.handle(InputRequest::SetCursor(char_at_column(
                    self.input.value(),
                    column,
                )));
            }
            return Some(WidgetEvent::Pressed);
        }
        if !self.focused {
            return None;
        }
        if let Event::Paste(text) = event {
            let mut changed = false;
            for ch in text.chars().filter(|c| !c.is_control()) {
                changed |= self.input.handle(InputRequest::InsertChar(ch)).is_some();
            }
            return changed.then_some(WidgetEvent::Changed);
        }
        let key = key(event)?;
        match key.code {
            KeyCode::Enter => return Some(WidgetEvent::Submitted),
            KeyCode::Esc => return Some(WidgetEvent::Cancelled),
            _ => {}
        }
        let changed = self.input.handle_event(event)?;
        changed.value.then_some(WidgetEvent::Changed)
    }
}

/// The part of `text` from column `skip` that fits in `room` columns.
fn slice(text: &str, skip: usize, room: usize) -> String {
    let mut out = String::new();
    let mut at = 0;
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if at < skip {
            at += w;
            continue;
        }
        if used + w > room {
            break;
        }
        used += w;
        out.push(ch);
    }
    out
}

/// The cursor position (in characters, as tui-input counts) of display column `column`.
fn char_at_column(text: &str, column: usize) -> usize {
    let mut at = 0;
    for (i, ch) in text.chars().enumerate() {
        let w = ch.width().unwrap_or(0);
        if at + w > column {
            return i;
        }
        at += w;
    }
    text.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use crossterm::event::KeyModifiers;

    #[test]
    fn fields_with_labels_hints_placeholders_and_borders() {
        let t = theme();
        let fields = [
            field("Host")
                .placeholder("api.example.com")
                .hint("A host, host:port or a URL"),
            field("Path").value("/v1/home").focused(true),
            field("Disabled").value("not editable").disabled(true),
            field("").value("a value far too long for the room it is given here"),
            field("Bordered")
                .value("GET api.example.com")
                .bordered(true)
                .focused(true),
        ];
        let out = render(30, 12, |f| {
            let mut y = 0;
            for field in &fields {
                field.draw(f, Rect::new(0, y, 30, field.height()), &t);
                y += field.height();
            }
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn typing_editing_and_submitting() {
        let mut f = field("Host").focused(true);
        assert_eq!(
            f.handle(&press(KeyCode::Char('a'))),
            Some(WidgetEvent::Changed)
        );
        f.handle(&press(KeyCode::Char('b')));
        f.handle(&press(KeyCode::Char('c')));
        assert_eq!(f.text(), "abc");
        // A cursor move changes nothing.
        assert_eq!(f.handle(&press(KeyCode::Left)), None);
        assert_eq!(
            f.handle(&press(KeyCode::Backspace)),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(f.text(), "ac");
        // Ctrl+U clears the line, as in a shell.
        f.handle(&press_with(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(f.text(), "");
        assert_eq!(
            f.handle(&Event::Paste("x\ny".into())),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(f.text(), "xy");
        assert_eq!(
            f.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Submitted)
        );
        assert_eq!(f.handle(&press(KeyCode::Esc)), Some(WidgetEvent::Cancelled));
        f.focused = false;
        assert_eq!(f.handle(&press(KeyCode::Char('z'))), None);
        f.disabled = true;
        f.focused = true;
        assert_eq!(f.handle(&press(KeyCode::Char('z'))), None);
    }

    #[test]
    fn a_click_asks_for_the_focus_and_places_the_cursor() {
        let t = theme();
        let mut f = field("Host").value("example.com");
        render(20, 2, |frame| f.draw(frame, Rect::new(0, 0, 20, 2), &t));
        assert_eq!(f.handle(&click_at(0, 0)), Some(WidgetEvent::Pressed));
        assert_eq!(f.handle(&click_at(0, 3)), None);
        f.focused = true;
        // The text starts a column in: column 4 is the fourth character.
        assert_eq!(f.handle(&click_at(4, 1)), Some(WidgetEvent::Pressed));
        assert_eq!(f.input.cursor(), 3);
    }

    #[test]
    fn long_text_scrolls_to_keep_the_cursor_in_view() {
        let t = theme();
        let f = field("")
            .value("https://api.example.com/v1/home?debug=1")
            .focused(true);
        let out = render(16, 1, |frame| f.draw(frame, Rect::new(0, 0, 16, 1), &t));
        insta::assert_snapshot!(out);
        assert_eq!(slice("日本語abc", 2, 4), "本語");
        assert_eq!(char_at_column("日本語", 3), 1);
    }
}
