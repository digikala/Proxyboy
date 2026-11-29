//! `Splitter` of `src/components/Splitter.tsx`, from
//! `crates/proxyboy-app/src/widgets/splitter.rs`: two panes with a draggable divider.
//! The fixed pane's size is in columns (rows when stacked) and is remembered per
//! `storage_key` under `tui.split.<key>` in ui-prefs.json (`Prefs::splitter`), so the
//! app's pixel sizes under `split.<key>` stay as they are (CONVENTIONS.md, Persistence).
//!
//! The model owns the `Splitter` (the size, as React kept it in component state);
//! `draw` lays the two panes out, draws the one-column divider (`bg-line`, wire while
//! it has the focus or is dragged) and returns the panes' rectangles for the owner to
//! fill. A pane that is put away is the owner's business: it draws the other in the
//! whole area and does not draw the splitter.
//!
//! In an area too small for the remembered size the fixed pane gives way so the other
//! keeps `min_other`; the size itself stays the user's.
//!
//! Mouse: a press on the divider, or on the column either side of it (the app's 9px hit
//! area), starts a drag (`Pressed`); every move answers `Changed` with the new size in
//! `size`; the release answers `Submitted`, the moment the app saves. Keys, while it has
//! the focus: the arrows along its axis nudge it a column, Shift+arrow four (the app's
//! 10 and 40 px), each answering `Changed`, after which the app saves too. So the owner
//! saves on `Submitted`, and on `Changed` while `dragging` is false.

use std::cell::Cell;

use crossterm::event::{Event, KeyCode, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{key, WidgetEvent};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Panes side by side.
    Row,
    /// Panes stacked.
    Column,
}

/// Which pane has the fixed size; the other fills the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fixed {
    First,
    Second,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Splitter {
    pub direction: Direction,
    pub fixed: Fixed,
    /// The fixed pane's size as the user left it, in columns or rows.
    pub size: u16,
    pub min: u16,
    pub max: u16,
    /// Room always left for the other pane.
    pub min_other: u16,
    pub storage_key: String,
    pub focused: bool,
    pub dragging: bool,
    /// The area at the last draw, for the pointer and the keys.
    container: Cell<Rect>,
    /// The divider's column (or row) at the last draw.
    divider: Cell<Rect>,
}

/// With the TSX's defaults (`min` 120px, `max` 2000px, `minOther` 80px) in columns.
pub fn splitter(
    direction: Direction,
    fixed: Fixed,
    initial: u16,
    storage_key: impl Into<String>,
) -> Splitter {
    Splitter {
        direction,
        fixed,
        size: initial,
        min: 12,
        max: 200,
        min_other: 8,
        storage_key: storage_key.into(),
        focused: false,
        dragging: false,
        container: Cell::new(Rect::default()),
        divider: Cell::new(Rect::default()),
    }
}

impl Splitter {
    pub fn min(mut self, min: u16) -> Self {
        self.min = min;
        self
    }

    pub fn max(mut self, max: u16) -> Self {
        self.max = max;
        self
    }

    pub fn min_other(mut self, min_other: u16) -> Self {
        self.min_other = min_other;
        self
    }

    /// The size remembered in ui-prefs.json, when there is one.
    pub fn stored(mut self, stored: Option<u16>) -> Self {
        if let Some(size) = stored.filter(|s| *s > 0) {
            self.size = size;
        }
        self
    }

    fn row(&self) -> bool {
        self.direction == Direction::Row
    }

    fn total(&self, area: Rect) -> u16 {
        if self.row() {
            area.width
        } else {
            area.height
        }
    }

    /// Always leave room for the flexible pane; `min` wins when both cannot fit, as
    /// `Math.max(min, ..)` does.
    pub fn clamp(&self, value: u16, total: u16) -> u16 {
        self.min.max(
            value
                .min(self.max)
                .min(total.saturating_sub(self.min_other)),
        )
    }

    /// The panes and the divider in `area`: first, divider, second.
    pub fn split(&self, area: Rect) -> (Rect, Rect, Rect) {
        let total = self.total(area);
        // The fixed pane gives way in a small area; the divider takes one cell.
        let room = total.saturating_sub(1);
        let fixed = self.clamp(self.size, total).min(room);
        let first = match self.fixed {
            Fixed::First => fixed,
            Fixed::Second => room - fixed,
        };
        let second = room - first;
        if self.row() {
            (
                Rect::new(area.x, area.y, first, area.height),
                Rect::new(area.x + first, area.y, total.min(1), area.height),
                Rect::new(area.x + first + 1, area.y, second, area.height),
            )
        } else {
            (
                Rect::new(area.x, area.y, area.width, first),
                Rect::new(area.x, area.y + first, area.width, total.min(1)),
                Rect::new(area.x, area.y + first + 1, area.width, second),
            )
        }
    }

    /// Draws the divider and returns the two panes.
    pub fn draw(&self, f: &mut Frame, area: Rect, theme: &Theme) -> (Rect, Rect) {
        let (first, divider, second) = self.split(area);
        self.container.set(area);
        self.divider.set(divider);
        let lit = self.focused || self.dragging;
        let style = Style::new().fg(if lit { theme.wire } else { theme.line });
        let (glyph, count) = if self.row() {
            ("│\n", divider.height)
        } else {
            ("─", divider.width)
        };
        if !divider.is_empty() {
            f.render_widget(
                Paragraph::new(glyph.repeat(count as usize)).style(style),
                divider,
            );
        }
        (first, second)
    }

    /// The divider with a cell either side, where a press starts a drag.
    fn grip(&self) -> Rect {
        let d = self.divider.get();
        if d.is_empty() {
            return d;
        }
        if self.row() {
            Rect::new(d.x.saturating_sub(1), d.y, d.width + 2, d.height)
        } else {
            Rect::new(d.x, d.y.saturating_sub(1), d.width, d.height + 2)
        }
    }

    fn drag_to(&mut self, at: Position) {
        let area = self.container.get();
        let total = self.total(area);
        let offset = if self.row() {
            at.x.saturating_sub(area.x)
        } else {
            at.y.saturating_sub(area.y)
        };
        let raw = match self.fixed {
            Fixed::First => offset,
            // The divider's own cell is not the second pane's.
            Fixed::Second => total.saturating_sub(offset + 1),
        };
        self.size = self.clamp(raw, total);
    }

    /// The same move without a pointer.
    fn nudge(&mut self, forward: bool, large: bool) {
        let total = self.total(self.container.get());
        let delta = if large { 4 } else { 1 };
        let grow = forward == (self.fixed == Fixed::First);
        let next = if grow {
            self.size.saturating_add(delta)
        } else {
            self.size.saturating_sub(delta)
        };
        self.size = self.clamp(next, total);
    }

    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if let Event::Mouse(mouse) = event {
            let at = Position::new(mouse.column, mouse.row);
            return match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) if self.grip().contains(at) => {
                    self.dragging = true;
                    Some(WidgetEvent::Pressed)
                }
                MouseEventKind::Drag(MouseButton::Left) if self.dragging => {
                    let before = self.size;
                    self.drag_to(at);
                    (self.size != before).then_some(WidgetEvent::Changed)
                }
                MouseEventKind::Up(MouseButton::Left) if self.dragging => {
                    self.dragging = false;
                    Some(WidgetEvent::Submitted)
                }
                _ => None,
            };
        }
        if !self.focused {
            return None;
        }
        let key = key(event)?;
        let forward = match (self.row(), key.code) {
            (true, KeyCode::Right) | (false, KeyCode::Down) => true,
            (true, KeyCode::Left) | (false, KeyCode::Up) => false,
            _ => return None,
        };
        self.nudge(forward, key.modifiers.contains(KeyModifiers::SHIFT));
        Some(WidgetEvent::Changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use crossterm::event::MouseEvent;

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn sources() -> Splitter {
        splitter(Direction::Row, Fixed::First, 24, "sources")
            .min(16)
            .max(42)
            .min_other(64)
    }

    #[test]
    fn a_size_is_kept_between_min_max_and_the_room_of_the_other_pane() {
        let s = sources();
        assert_eq!(s.clamp(30, 144), 30);
        assert_eq!(s.clamp(10, 144), 16);
        assert_eq!(s.clamp(90, 144), 42);
        // 90 wide: the other pane keeps 64, so 26 at most.
        assert_eq!(s.clamp(30, 90), 26);
        // Too small for both: min wins.
        assert_eq!(s.clamp(30, 70), 16);
        assert_eq!(sources().stored(Some(30)).size, 30);
        assert_eq!(sources().stored(Some(0)).size, 24);
    }

    #[test]
    fn side_by_side_and_stacked() {
        let t = theme();
        let row = splitter(Direction::Row, Fixed::First, 8, "a").min(4);
        let column = splitter(Direction::Column, Fixed::Second, 2, "b")
            .min(1)
            .min_other(1);
        let mut focused = row.clone();
        focused.focused = true;
        let out = render(40, 6, |f| {
            let (left, right) = row.draw(f, Rect::new(0, 0, 20, 6), &t);
            f.render_widget(Paragraph::new("first"), left);
            let (top, bottom) = column.draw(f, right, &t);
            f.render_widget(Paragraph::new("flows"), top);
            f.render_widget(Paragraph::new("inspector"), bottom);
            focused.draw(f, Rect::new(21, 0, 19, 6), &t);
        });
        insta::assert_snapshot!(out);
    }

    #[test]
    fn dragging_reports_the_new_size() {
        let t = theme();
        let mut s = splitter(Direction::Row, Fixed::First, 10, "a")
            .min(4)
            .min_other(8);
        render(40, 4, |f| {
            s.draw(f, Rect::new(0, 0, 40, 4), &t);
        });
        // Not on the divider (column 10): nothing.
        assert_eq!(s.handle(&click_at(5, 1)), None);
        // The column beside it grips it.
        assert_eq!(s.handle(&click_at(11, 1)), Some(WidgetEvent::Pressed));
        assert!(s.dragging);
        assert_eq!(
            s.handle(&mouse(MouseEventKind::Drag(MouseButton::Left), 20, 1)),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(s.size, 20);
        // Past the other pane's room: held at 40 - 8.
        s.handle(&mouse(MouseEventKind::Drag(MouseButton::Left), 39, 1));
        assert_eq!(s.size, 32);
        assert_eq!(
            s.handle(&mouse(MouseEventKind::Up(MouseButton::Left), 39, 1)),
            Some(WidgetEvent::Submitted)
        );
        assert!(!s.dragging);
        assert_eq!(
            s.handle(&mouse(MouseEventKind::Drag(MouseButton::Left), 20, 1)),
            None
        );
    }

    #[test]
    fn arrows_nudge_it_when_focused() {
        let t = theme();
        let mut s = splitter(Direction::Column, Fixed::Second, 10, "inspector").min(4);
        render(20, 30, |f| {
            s.draw(f, Rect::new(0, 0, 20, 30), &t);
        });
        assert_eq!(s.handle(&press(KeyCode::Up)), None);
        s.focused = true;
        // The second pane is fixed: Up moves the divider up, so it grows.
        assert_eq!(s.handle(&press(KeyCode::Up)), Some(WidgetEvent::Changed));
        assert_eq!(s.size, 11);
        s.handle(&press_with(KeyCode::Down, KeyModifiers::SHIFT));
        assert_eq!(s.size, 7);
        assert_eq!(s.handle(&press(KeyCode::Left)), None);
    }
}
