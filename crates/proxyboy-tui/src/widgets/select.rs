//! `Select` of `src/components/ui.tsx`, from `crates/proxyboy-app/src/widgets/select.rs`
//! (gpui-component's `Select`: a trigger and a popup list). The trigger is styled as the
//! field (`border-strong bg-field text-fg`, the chosen label and a `▾`), dimmed while
//! disabled; the list draws on the menu surface with `bg-select` on the highlighted row
//! and `✓` beside the chosen one.
//!
//! The trigger draws where the owner lays it out; the list is a popup (D5) and draws
//! with `draw_popup`, after everything else, under the trigger or above it when there
//! is no room below. While it is open it owns the keys.
//!
//! Closed and focused: Enter, Space, Down and Up open it; a click on the trigger opens
//! it too (`Pressed`, so the owner can take the focus and treat it as the popup). Open:
//! Up, Down, `j`, `k`, Home and End move the highlight, Enter or a click on an option
//! chooses (`Selected(i)`, the `SelectEvent::Confirm` of the app), Escape or a click
//! elsewhere closes it (`Cancelled`).

use crossterm::event::{Event, KeyCode};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

use super::reveal::nearest;
use super::{click, fit, is_activate, key, width, Hit, WidgetEvent};
use crate::theme::Theme;

/// An `<option>`: the value it stands for and its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// The most rows the open list shows before it scrolls.
const MAX_ROWS: u16 = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Select {
    pub options: Vec<SelectOption>,
    pub selected: Option<usize>,
    pub open: bool,
    /// The row the keyboard is on while open.
    pub highlighted: usize,
    /// The first visible row of the open list.
    pub offset: usize,
    pub small: bool,
    pub disabled: bool,
    pub focused: bool,
    /// `aria-label`, for the hint bar.
    pub label: Option<String>,
    trigger: Hit,
    list: Hit,
}

/// A select over `options` with the one whose value is `selected` chosen.
pub fn select(options: Vec<SelectOption>, selected: &str) -> Select {
    let selected = options.iter().position(|o| o.value == selected);
    Select {
        options,
        selected,
        open: false,
        highlighted: selected.unwrap_or(0),
        offset: 0,
        small: false,
        disabled: false,
        focused: false,
        label: None,
        trigger: Hit::default(),
        list: Hit::default(),
    }
}

impl Select {
    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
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

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The chosen option's value.
    pub fn value(&self) -> Option<&str> {
        self.selected
            .and_then(|i| self.options.get(i))
            .map(|o| o.value.as_str())
    }

    /// The trigger's width that fits the longest label: padding, label, gap and `▾`.
    pub fn width(&self) -> u16 {
        let longest = self
            .options
            .iter()
            .map(|o| width(&o.label))
            .max()
            .unwrap_or(0);
        (longest + 4) as u16
    }

    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) {
        let area = Rect::new(area.x, area.y, area.width, area.height.min(1));
        self.trigger.set(area);
        if area.width < 3 {
            return;
        }
        let dim = if self.disabled {
            Modifier::DIM
        } else {
            Modifier::empty()
        };
        let label = self
            .selected
            .and_then(|i| self.options.get(i))
            .map_or("", |o| o.label.as_str());
        // `px-2`: a column each side; the caret in the last column but one.
        let room = area.width as usize - 3;
        let caret = if self.focused && !self.disabled {
            theme.focused_border()
        } else {
            theme.dim_text()
        };
        let line = Line::from(vec![
            Span::raw(" "),
            Span::raw(fit(label, room)),
            Span::styled("▾", caret.bg(theme.field)),
            Span::raw(" "),
        ])
        .style(theme.field_style().add_modifier(dim));
        f.render_widget(Paragraph::new(line), area);
    }

    /// The open list's rectangle in `frame`, under the trigger or above it.
    fn popup_rect(&self, frame: Rect) -> Rect {
        let trigger = self.trigger.get();
        let rows = (self.options.len() as u16).min(MAX_ROWS);
        let h = rows + 2;
        let w = self
            .width()
            .saturating_add(2)
            .max(trigger.width)
            .min(frame.width);
        let x = trigger.x.min(frame.right().saturating_sub(w));
        let below = frame.bottom().saturating_sub(trigger.bottom());
        let above = trigger.y.saturating_sub(frame.y);
        if below >= h || below >= above {
            Rect::new(x, trigger.bottom(), w, h.min(below))
        } else {
            Rect::new(x, trigger.y.saturating_sub(h.min(above)), w, h.min(above))
        }
    }

    /// The open list, drawn last. Nothing when closed.
    pub fn draw_popup(&self, f: &mut Frame, frame: Rect, theme: &Theme) {
        if !self.open {
            self.list.set(Rect::default());
            return;
        }
        let rect = self.popup_rect(frame);
        self.list.set(rect);
        if rect.height < 3 || rect.width < 4 {
            return;
        }
        f.render_widget(Clear, rect);
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(theme.strong_border().bg(theme.menu))
            .style(theme.menu_style());
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        let visible = inner.height as usize;
        let room = (inner.width as usize).saturating_sub(3);
        let lines: Vec<Line> = self
            .options
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(visible)
            .map(|(i, option)| {
                let mark = if self.selected == Some(i) { "✓" } else { " " };
                let text = format!("{mark} {} ", fit(&option.label, room));
                if i == self.highlighted {
                    Line::styled(text, theme.selected_row())
                } else {
                    Line::styled(text, theme.menu_style())
                }
            })
            .collect();
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn move_to(&mut self, row: usize) {
        if self.options.is_empty() {
            return;
        }
        self.highlighted = row.min(self.options.len() - 1);
        let visible = (self.options.len()).min(MAX_ROWS as usize);
        self.offset = nearest(self.offset, visible, self.highlighted);
    }

    fn open_list(&mut self) {
        self.open = true;
        self.offset = 0;
        self.move_to(self.selected.unwrap_or(0));
    }

    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if self.disabled {
            return None;
        }
        if !self.open {
            if self.trigger.clicked(event) {
                self.open_list();
                return Some(WidgetEvent::Pressed);
            }
            let key = key(event)?;
            let opens = is_activate(key) || matches!(key.code, KeyCode::Down | KeyCode::Up);
            if self.focused && opens && !self.options.is_empty() {
                self.open_list();
                return Some(WidgetEvent::Pressed);
            }
            return None;
        }
        if let Some(at) = click(event) {
            let list = self.list.get();
            // Inside the border: an option.
            if list.contains(at) {
                let row = at.y as usize;
                let top = list.y as usize + 1;
                if row >= top && row < list.bottom() as usize - 1 {
                    let i = self.offset + row - top;
                    if i < self.options.len() {
                        return Some(self.choose(i));
                    }
                }
                return None;
            }
            self.open = false;
            return Some(WidgetEvent::Cancelled);
        }
        let key = key(event)?;
        match key.code {
            KeyCode::Esc => {
                self.open = false;
                Some(WidgetEvent::Cancelled)
            }
            KeyCode::Enter | KeyCode::Char(' ') => Some(self.choose(self.highlighted)),
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_to(self.highlighted + 1);
                None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_to(self.highlighted.saturating_sub(1));
                None
            }
            KeyCode::Home | KeyCode::Char('g') => {
                self.move_to(0);
                None
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.move_to(usize::MAX);
                None
            }
            _ => None,
        }
    }

    fn choose(&mut self, i: usize) -> WidgetEvent {
        self.selected = Some(i);
        self.highlighted = i;
        self.open = false;
        WidgetEvent::Selected(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, render, theme};

    /// The `<option>`s of FindRow.tsx's "Where to look" select.
    fn fields() -> Vec<SelectOption> {
        vec![
            SelectOption::new("url", "URL"),
            SelectOption::new("host", "Host"),
            SelectOption::new("path", "Path"),
            SelectOption::new("headers", "Headers"),
            SelectOption::new("body", "Body"),
        ]
    }

    #[test]
    fn closed_triggers_focused_and_disabled() {
        let t = theme();
        let a = select(fields(), "url");
        let b = select(fields(), "host").small(true).focused(true);
        let c = select(fields(), "path").disabled(true);
        let out = render(14, 3, |f| {
            a.draw(f, Rect::new(0, 0, 12, 1), &t);
            b.draw(f, Rect::new(0, 1, 12, 1), &t);
            c.draw(f, Rect::new(0, 2, 12, 1), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_open_list_under_the_trigger() {
        let t = theme();
        let mut s = select(fields(), "host").focused(true);
        render(20, 9, |f| s.draw(f, Rect::new(1, 1, 12, 1), &t));
        assert_eq!(s.handle(&press(KeyCode::Down)), Some(WidgetEvent::Pressed));
        assert!(s.open);
        s.handle(&press(KeyCode::Char('j')));
        let out = render(20, 9, |f| {
            s.draw(f, Rect::new(1, 1, 12, 1), &t);
            s.draw_popup(f, f.area(), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn keys_and_clicks_choose_and_close() {
        let t = theme();
        let mut s = select(fields(), "url").focused(true);
        render(20, 9, |f| s.draw(f, Rect::new(0, 0, 12, 1), &t));
        assert_eq!(s.handle(&press(KeyCode::Enter)), Some(WidgetEvent::Pressed));
        s.handle(&press(KeyCode::Down));
        s.handle(&press(KeyCode::Down));
        assert_eq!(
            s.handle(&press(KeyCode::Enter)),
            Some(WidgetEvent::Selected(2))
        );
        assert!(!s.open);
        assert_eq!(s.value(), Some("path"));

        // A click on the trigger opens; on an option chooses it.
        assert_eq!(s.handle(&click_at(3, 0)), Some(WidgetEvent::Pressed));
        render(20, 9, |f| {
            s.draw(f, Rect::new(0, 0, 12, 1), &t);
            s.draw_popup(f, f.area(), &t);
        });
        // The list's border is row 1; URL is row 2, Headers row 5.
        assert_eq!(s.handle(&click_at(3, 5)), Some(WidgetEvent::Selected(3)));
        assert_eq!(s.value(), Some("headers"));

        // Escape and a click elsewhere close it without choosing.
        s.handle(&press(KeyCode::Up));
        assert!(s.open);
        assert_eq!(s.handle(&press(KeyCode::Esc)), Some(WidgetEvent::Cancelled));
        s.handle(&press(KeyCode::Up));
        render(20, 9, |f| s.draw_popup(f, f.area(), &t));
        assert_eq!(s.handle(&click_at(19, 8)), Some(WidgetEvent::Cancelled));
        assert_eq!(s.value(), Some("headers"));

        s.disabled = true;
        assert_eq!(s.handle(&press(KeyCode::Enter)), None);
    }
}
