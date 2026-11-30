//! The terminal counterparts of `crates/proxyboy-app/src/widgets`, one module per
//! widget. Each is a function or a small struct with `draw(&self, f, area, theme)` and,
//! where it takes input, `handle(&mut self, event) -> Option<WidgetEvent>` saying what
//! happened (CONVENTIONS.md, Framework). State the model has to keep (a field's text,
//! a switch's position) lives in the struct the model owns; nothing is kept behind the
//! caller's back except the `Hit` rectangle a widget records while drawing, so a click
//! can be looked up (ARCHITECTURE.md D5).
//!
//! Hover does not exist in a terminal, so every `hover:` state of the CSS is dropped;
//! the focus outline (`focus-visible`, wire) becomes wire brackets or a wire border.
//! Text is clipped by display width with `…` (D7), never wrapped except where the app
//! wraps too.
//!
//! No counterpart here: `icon_button` (there are no icons; a `Button` with a short
//! label stands in), `tooltip` (no hover: `tooltip::hint` is a one-line hint for the
//! status bar), `reveal` (the scroll-into-view of a focused element becomes
//! `reveal::nearest` for lists), and the gallery, which is `examples/gallery.rs`.

// The frame and the views draw with these from WP5 on; until then only the tests and
// the gallery do.
#![allow(dead_code)]

pub mod button;
pub mod caption;
pub mod card;
pub mod checkbox;
pub mod clipboard;
pub mod dialog;
pub mod editor;
pub mod empty_state;
pub mod field;
pub mod filter_chip;
pub mod json_tree;
pub mod kbd;
pub mod level_badge;
pub mod live_chip;
pub mod picker;
pub mod reveal;
pub mod rule_list;
pub mod segmented;
pub mod select;
pub mod splitter;
pub mod status_color;
pub mod switch;
pub mod tabs;
pub mod tag;
pub mod text_input;
pub mod toast;
pub mod tooltip;

use std::cell::Cell;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

/// What a widget did with an event. The view turns it into an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetEvent {
    /// A button was pressed, a row opened, a chip clicked.
    Pressed,
    /// The widget's value changed (a field's text, a switch, a checkbox, a splitter's
    /// size); the new value is in the widget.
    Changed,
    /// Enter in a field.
    Submitted,
    /// Escape, or a click outside a popup.
    Cancelled,
    /// One of several was chosen: a tab, a segment, an option, a row, a button of a row.
    Selected(usize),
}

/// The display width of a string, as the terminal lays it out.
pub fn width(text: &str) -> usize {
    text.width()
}

/// `text` clipped to `max` columns by display width, ending in `…` when something was
/// cut (`truncate` of the CSS). A width of zero gives nothing; one gives `…` alone.
pub fn truncate(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let room = max - 1;
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > room {
            break;
        }
        used += w;
        out.push(ch);
    }
    out.push('…');
    out
}

/// `text` at exactly `max` columns: clipped with `…`, or padded with spaces.
pub fn fit(text: &str, max: usize) -> String {
    let mut out = truncate(text, max);
    let used = out.width();
    out.extend(std::iter::repeat_n(' ', max.saturating_sub(used)));
    out
}

/// `text` broken into lines of at most `max` columns at spaces, as the CSS wraps a
/// paragraph: runs of spaces collapse, a word longer than the line is cut by display
/// width. The one place widgets wrap is through this, so the number of lines a text
/// takes is known before it is drawn (ratatui's own count is behind an unstable
/// feature).
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if max == 0 {
        return lines;
    }
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        for word in paragraph.split_whitespace() {
            let mut word = word;
            let mut w = word.width();
            if used > 0 && used + 1 + w <= max {
                line.push(' ');
                line.push_str(word);
                used += 1 + w;
                continue;
            }
            if used > 0 {
                lines.push(std::mem::take(&mut line));
            }
            // A word wider than the line: as much as fits, then the rest on the next.
            while w > max {
                let mut cut = 0;
                let mut cols = 0;
                for (i, ch) in word.char_indices() {
                    let cw = ch.width().unwrap_or(0);
                    if cols + cw > max {
                        break;
                    }
                    cols += cw;
                    cut = i + ch.len_utf8();
                }
                if cut == 0 {
                    // A wide character in a one-column line: it goes alone.
                    cut = word.chars().next().map_or(word.len(), char::len_utf8);
                }
                lines.push(word[..cut].to_string());
                word = &word[cut..];
                w = word.width();
            }
            line.push_str(word);
            used = w;
        }
        if used > 0 || paragraph.trim().is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// The key of an event, when it is a press or a repeat. Releases are ignored
/// everywhere (D3): the kitty protocol reports them, the app acts on the press.
pub fn key(event: &Event) -> Option<&KeyEvent> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => Some(key),
        _ => None,
    }
}

/// Enter or Space: what presses the focused control.
pub fn is_activate(key: &KeyEvent) -> bool {
    matches!(key.code, KeyCode::Enter | KeyCode::Char(' '))
}

/// Where the left button went down, if the event is that.
pub fn click(event: &Event) -> Option<Position> {
    match event {
        Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
            Some(Position::new(mouse.column, mouse.row))
        }
        _ => None,
    }
}

/// The rectangle a widget was last drawn in, recorded during `draw(&self, ..)` so that
/// `handle` can tell whether a click was on it. A `Cell`, since drawing takes `&self`.
#[derive(Clone, Debug, Default)]
pub struct Hit(Cell<Rect>);

impl Hit {
    pub fn set(&self, area: Rect) {
        self.0.set(area);
    }

    pub fn get(&self) -> Rect {
        self.0.get()
    }

    pub fn contains(&self, position: Position) -> bool {
        self.0.get().contains(position)
    }

    /// True for a left click inside the last drawn rectangle.
    pub fn clicked(&self, event: &Event) -> bool {
        click(event).is_some_and(|p| self.contains(p))
    }
}

impl PartialEq for Hit {
    fn eq(&self, _: &Self) -> bool {
        // Where a widget was drawn is not part of its value.
        true
    }
}

/// Rows of `area` from `y` for `height` rows, clipped to it.
pub fn rows(area: Rect, y: u16, height: u16) -> Rect {
    let top = area.y.saturating_add(y);
    if top >= area.bottom() {
        return Rect::new(area.x, area.bottom(), area.width, 0);
    }
    Rect::new(area.x, top, area.width, height.min(area.bottom() - top))
}

/// `width` columns of `area` from `x`, clipped to it.
pub fn cols(area: Rect, x: u16, width: u16) -> Rect {
    let left = area.x.saturating_add(x);
    if left >= area.right() {
        return Rect::new(area.right(), area.y, 0, area.height);
    }
    Rect::new(left, area.y, width.min(area.right() - left), area.height)
}

#[cfg(test)]
pub(crate) mod test {
    //! Snapshots: a widget drawn into a `TestBackend` of a fixed size, the buffer as
    //! text (ARCHITECTURE.md D10). Every snapshot is also checked for D7: nothing
    //! outside ASCII, box drawing and the allowed symbols.

    use ratatui::backend::TestBackend;
    use ratatui::{Frame, Terminal};

    use crate::theme::Theme;

    pub const ALLOWED: &str = "▸▾●▲✓✗…·→";

    /// The half blocks of the pairing code (`screens/expose/qr.rs`), allowed for the QR
    /// code only: two modules to a cell is what makes a code fit a terminal.
    pub const QR: &str = "▀▄█";

    pub fn allowed(ch: char) -> bool {
        ch.is_ascii() || ('\u{2500}'..='\u{257f}').contains(&ch) || ALLOWED.contains(ch)
    }

    /// The dark theme, in which every snapshot is taken.
    pub fn theme() -> Theme {
        Theme::dark()
    }

    pub fn render(width: u16, height: u16, draw: impl FnOnce(&mut Frame)) -> String {
        checked(width, height, draw, allowed)
    }

    /// `render` for a screen that may show the pairing code: the half blocks pass too.
    pub fn render_qr(width: u16, height: u16, draw: impl FnOnce(&mut Frame)) -> String {
        checked(width, height, draw, |ch| allowed(ch) || QR.contains(ch))
    }

    fn checked(
        width: u16,
        height: u16,
        draw: impl FnOnce(&mut Frame),
        allowed: impl Fn(char) -> bool,
    ) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a test terminal");
        terminal.draw(draw).expect("a frame");
        let out = terminal.backend().to_string();
        for ch in out.chars() {
            assert!(
                allowed(ch),
                "glyph {ch:?} (U+{:04X}) is outside D7",
                ch as u32
            );
        }
        out
    }

    /// The local clock (`12:04:11` and `12:04:11.208`) as a fixed text of the same width:
    /// the flows' times are shown in the machine's time zone, and a snapshot must not
    /// depend on where the tests run.
    pub fn redact_clock(text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let fits = |at: usize, shape: &str| {
            at + shape.chars().count() <= chars.len()
                && shape.chars().zip(&chars[at..]).all(|(s, c)| match s {
                    'd' => c.is_ascii_digit(),
                    other => other == *c,
                })
        };
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            if fits(i, "dd:dd:dd.ddd") {
                out.push_str("hh:mm:ss.mmm");
                i += 12;
            } else if fits(i, "dd:dd:dd") {
                out.push_str("hh:mm:ss");
                i += 8;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }

    pub fn press(code: crossterm::event::KeyCode) -> crossterm::event::Event {
        crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
            code,
            crossterm::event::KeyModifiers::NONE,
        ))
    }

    pub fn press_with(
        code: crossterm::event::KeyCode,
        modifiers: crossterm::event::KeyModifiers,
    ) -> crossterm::event::Event {
        crossterm::event::Event::Key(crossterm::event::KeyEvent::new(code, modifiers))
    }

    pub fn click_at(column: u16, row: u16) -> crossterm::event::Event {
        crossterm::event::Event::Mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::NONE,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_by_display_width_with_an_ellipsis() {
        assert_eq!(truncate("hello", 10), "hello");
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello", 4), "hel…");
        assert_eq!(truncate("hello", 1), "…");
        assert_eq!(truncate("hello", 0), "");
        // A wide character takes two columns and is never split.
        assert_eq!(truncate("日本語", 6), "日本語");
        assert_eq!(truncate("日本語", 5), "日本…");
        assert_eq!(truncate("日本語", 4), "日…");
        assert_eq!(truncate("日本語", 2), "…");
        // Combining marks take no columns.
        assert_eq!(truncate("e\u{301}abc", 3), "e\u{301}a…");
        assert_eq!(width("日本語"), 6);
    }

    #[test]
    fn fit_pads_or_clips_to_the_width() {
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("日本", 5), "日本 ");
        assert_eq!(fit("", 0), "");
    }

    #[test]
    fn wrap_breaks_at_spaces_by_display_width() {
        assert_eq!(
            wrap("No flows yet. Point an app at the proxy.", 18),
            vec!["No flows yet.", "Point an app at", "the proxy."]
        );
        assert_eq!(wrap("short", 10), vec!["short"]);
        assert_eq!(wrap("a  b", 10), vec!["a b"]);
        assert_eq!(wrap("abcdefgh", 3), vec!["abc", "def", "gh"]);
        assert_eq!(wrap("日本語", 4), vec!["日本", "語"]);
        assert_eq!(wrap("one\ntwo", 10), vec!["one", "two"]);
        assert!(wrap("anything", 0).is_empty());
    }

    #[test]
    fn releases_are_not_keys() {
        let mut release = KeyEvent::new(KeyCode::Enter, crossterm::event::KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert!(key(&Event::Key(release)).is_none());
        assert!(key(&test::press(KeyCode::Enter)).is_some());
    }

    #[test]
    fn hits_know_their_clicks() {
        let hit = Hit::default();
        hit.set(Rect::new(2, 1, 4, 1));
        assert!(hit.clicked(&test::click_at(2, 1)));
        assert!(hit.clicked(&test::click_at(5, 1)));
        assert!(!hit.clicked(&test::click_at(6, 1)));
        assert!(!hit.clicked(&test::click_at(2, 2)));
        assert!(!hit.clicked(&test::press(KeyCode::Enter)));
    }

    #[test]
    fn rows_and_cols_clip_to_the_area() {
        let area = Rect::new(1, 1, 10, 5);
        assert_eq!(rows(area, 1, 2), Rect::new(1, 2, 10, 2));
        assert_eq!(rows(area, 4, 3), Rect::new(1, 5, 10, 1));
        assert_eq!(rows(area, 9, 1).height, 0);
        assert_eq!(cols(area, 8, 5), Rect::new(9, 1, 2, 5));
        assert_eq!(cols(area, 20, 1).width, 0);
    }
}
