//! The multi-line editor of the app's editable code view (`crates/reroute-app/src/
//! views/code_view.rs` with `editable: true`, `src/components/CodeView.tsx`), on
//! `tui-textarea-2` (ARCHITECTURE.md D9): a mock's file, a script, a text of Settings.
//!
//! As the app's: line numbers, soft wrap by default, the border wire while focused
//! (`focus-visible`), the placeholder in faint while empty. Tab and Shift+Tab are not
//! the editor's: they go on to the next control, as CodeMirror's `basicSetup` leaves Tab
//! to the browser. Escape stays in the editor and goes no further (App.tsx: "a code
//! editor uses Escape itself"). Every key with Ctrl or Alt that is not an editing key
//! here is left to the owner, so Ctrl+S, Ctrl+K, Ctrl+F, Ctrl+N, Ctrl+Q and the Alt verbs
//! keep working inside it; Ctrl+C quits, as everywhere in the TUI, and is never copy.
//!
//! Keys (Ctrl for the app's ⌘, Alt for ⌥): characters, Enter, Backspace, Delete,
//! Alt+Backspace and Alt+Delete (a word), Ctrl+Backspace (to the start of the line), the
//! arrows (Ctrl or Alt with Left/Right by words, Alt+B/Alt+F as macOS terminals send
//! Alt+Left/Right; Ctrl+Up/Down to the top and the end), Home/End (Ctrl for the whole
//! text), PageUp/PageDown, Shift with any move selects, Ctrl+A all, Ctrl+Z undo,
//! Ctrl+Shift+Z or Ctrl+Y redo, Ctrl+X cut to the clipboard. A bracketed paste goes in at
//! the cursor. The wheel scrolls; a click places the cursor and a drag selects.
//!
//! A read-only editor (a file of your own: "edit it in your own editor") moves and
//! selects but takes no edit.
//!
//! Find: Ctrl+F opens the editor's own find box, as the app's editors open their search
//! panel (`code_view.rs`: "without an owner the editor's own search panel opens on ⌘F").
//! It sits on the editor's top border at the right and looks as the inspector's find box
//! does: the field, `current/total` (in err when nothing matches), `▲ ▾ ✗`. The search is
//! the code view's (case-insensitive, at most 5000 matches; `find_ranges` here, since the
//! widgets build without the views for the gallery), not tui-textarea's regex search, so
//! no crate feature is needed. Enter or Down goes to the next match,
//! Shift+Enter or Up to the previous one (the cursor moves to it), Esc closes the box and
//! gives the keys back to the text; Ctrl+F again puts the keys in the box.
//!
//! Ctrl+/ toggles a line comment on the lines of the selection (`toggleLineComment`,
//! the app's `toggle_line_comment`) when the owner gives the editor a comment token
//! (`comment`): only a script's editor does. Terminals without the kitty keyboard
//! protocol send Ctrl+/ as Ctrl+7, which is the window's Connect; there the toggle is not
//! reachable.
//!
//! Completion: an owner that hands the editor a `Complete` (only the script's editor
//! does, with `script_completion::complete` of reroute-logic) gets a list of what the
//! script can name under the cursor, as CodeMirror's autocompletion offers it in the app.
//! It opens after a typed character when the text before the cursor ends in an
//! identifier character or `.`, and on Ctrl+Space whatever comes before. While it is
//! open: Up and Down (and Ctrl+P and Ctrl+N) move, wrapping round; Tab or Enter put the
//! item in place of the word typed, the cursor inside its `("")` or `()` or on the empty
//! line of a handler; Esc closes it and leaves the text; every other key goes to the text
//! and the list follows the edit or closes. A click on an item takes it; the wheel over
//! the list moves through it. It sits under the cursor (over it when there is no room),
//! at most `COMPLETION_ROWS` rows, never outside the editor's box.
//!
//! Colours: the editor has none of its own. An owner hands its ranges to `set_marks`
//! (line and byte offset in the line) or `set_ranges` (byte offsets in `text()`); the
//! find box's marks go over them.

use std::ops::Range;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;
use tui_textarea::{CursorMove, CursorRenderMode, Input, Key, TextArea, WrapMode};

use reroute_logic::script_completion::{Completion, Item};

use super::field::Field;
use super::{key, truncate, width, Hit, WidgetEvent};
use crate::theme::code::CodeTheme;
use crate::theme::Theme;

/// Marking more matches than this would cost more than it tells the reader: the code
/// view's `MAX_FIND_MATCHES`.
const MAX_FIND_MATCHES: usize = 5000;

/// The columns of the find box's field, as the inspector's.
const FIND_FIELD: u16 = 14;

/// The rows the completion list shows at once; it scrolls past them.
const COMPLETION_ROWS: usize = 8;

/// What a completing editor asks: the items at a byte offset of its text.
pub type Complete = fn(&str, usize) -> Completion;

/// A mark: from (line, byte) to (line, byte), and its style.
type Mark = ((usize, usize), (usize, usize), Style);

/// The editor's own find box.
#[derive(Clone, Debug, Default)]
struct Find {
    field: Field,
    /// The match the user is on, counted freely up and down, wrapped over the matches.
    index: isize,
    /// The matches as (line, start byte, end byte).
    matches: Vec<(usize, usize, usize)>,
    /// The keys go to the field rather than the text.
    typing: bool,
    /// Where ▲, ▾ and ✗ were drawn.
    previous: Hit,
    next: Hit,
    close: Hit,
}

impl Find {
    fn current(&self) -> Option<usize> {
        let count = self.matches.len();
        (count > 0).then(|| self.index.rem_euclid(count as isize) as usize)
    }
}

/// The completion list while it is open.
#[derive(Clone, Debug, Default)]
struct Popup {
    /// The bytes of `text()` an item goes in place of: the word before the cursor.
    replace: Range<usize>,
    items: Vec<Item>,
    selected: usize,
    /// The first item shown.
    offset: usize,
    /// Where the rows were last drawn.
    rows: Hit,
}

/// One editor's state, kept in the model.
#[derive(Clone, Debug)]
pub struct Editor {
    area: TextArea<'static>,
    pub placeholder: String,
    pub focused: bool,
    pub read_only: bool,
    /// Soft wrap, the app's default for a code view.
    pub wrap: bool,
    /// The line comment Ctrl+/ toggles; None leaves Ctrl+/ to the owner.
    pub comment: Option<&'static str>,
    /// What the completion list asks; None leaves the editor without one.
    complete: Option<Complete>,
    popup: Option<Popup>,
    /// The owner's colours.
    marks: Vec<Mark>,
    find: Option<Find>,
    /// Where the editor (its border included) was last drawn.
    hit: Hit,
}

impl Default for Editor {
    fn default() -> Self {
        Self::new("")
    }
}

/// The text split as the editor keeps it, a line per `\n`; a `\r` before it is dropped
/// on the screen only (the owner keeps the text it was given until an edit).
fn lines_of(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect()
}

impl Editor {
    pub fn new(text: &str) -> Self {
        let mut area = TextArea::new(lines_of(text));
        area.set_max_histories(200);
        area.set_cursor_line_style(Style::default());
        area.set_cursor_render_mode(CursorRenderMode::Hidden);
        Self {
            area,
            placeholder: String::new(),
            focused: false,
            read_only: false,
            wrap: true,
            comment: None,
            complete: None,
            popup: None,
            marks: Vec::new(),
            find: None,
            hit: Hit::default(),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// The line comment Ctrl+/ toggles (`//` for JavaScript).
    pub fn comment(mut self, token: &'static str) -> Self {
        self.comment = Some(token);
        self
    }

    /// The completion list, from what `complete` answers (the script's editor).
    pub fn completion(mut self, complete: Complete) -> Self {
        self.complete = Some(complete);
        self
    }

    /// The completion list is open.
    pub fn completion_open(&self) -> bool {
        self.popup.is_some()
    }

    /// The label of the item the open list is on.
    pub fn completion_choice(&self) -> Option<&'static str> {
        let popup = self.popup.as_ref()?;
        popup.items.get(popup.selected).map(|item| item.label)
    }

    /// The text, lines joined by `\n`: a text that ended in a newline still does.
    pub fn text(&self) -> String {
        self.area.lines().join("\n")
    }

    /// Replaces the text, as `set_content` of the app's code view: the same text leaves
    /// the cursor and the history alone; another starts again at the top.
    pub fn set_text(&mut self, text: &str) {
        if self.text() == text {
            return;
        }
        let mut area = TextArea::new(lines_of(text));
        area.set_max_histories(200);
        area.set_cursor_line_style(Style::default());
        area.set_cursor_render_mode(CursorRenderMode::Hidden);
        self.area = area;
        self.popup = None;
        self.refind();
    }

    /// Inserts `text` at the cursor, over the selection (a bracketed paste). False when
    /// nothing changed or the editor is read-only.
    pub fn insert(&mut self, text: &str) -> bool {
        if self.read_only || text.is_empty() {
            return false;
        }
        let changed = self.area.insert_str(text);
        if changed {
            self.refind();
        }
        changed
    }

    /// The cursor as (line, character), from 0.
    pub fn cursor(&self) -> (usize, usize) {
        self.area.cursor()
    }

    /// Moves the cursor to (line, character), clamped to the text.
    pub fn jump(&mut self, line: usize, column: usize) {
        self.area.cancel_selection();
        self.area.move_cursor(CursorMove::Jump(
            u16::try_from(line).unwrap_or(u16::MAX),
            u16::try_from(column).unwrap_or(u16::MAX),
        ));
    }

    /// Ranges of (line, byte offset in the line) to (line, byte offset) painted with a
    /// style over the text, as the owner's highlighter gives them; they replace the last
    /// ones. Byte offsets, as tui-textarea's custom highlights take them.
    pub fn set_marks(&mut self, marks: impl IntoIterator<Item = Mark>) {
        self.marks = marks.into_iter().collect();
    }

    /// Ranges of byte offsets in `text()` painted with a style, as `set_marks`.
    pub fn set_ranges(&mut self, ranges: impl IntoIterator<Item = (Range<usize>, Style)>) {
        let starts = self.line_starts();
        let marks = ranges
            .into_iter()
            .filter(|(range, _)| range.start < range.end)
            .map(|(range, style)| {
                (
                    place(&starts, range.start),
                    place(&starts, range.end),
                    style,
                )
            })
            .collect();
        self.marks = marks;
    }

    /// The byte offset in `text()` where each line starts.
    fn line_starts(&self) -> Vec<usize> {
        let mut at = 0;
        self.area
            .lines()
            .iter()
            .map(|line| {
                let start = at;
                at += line.len() + 1;
                start
            })
            .collect()
    }

    // ------------------------------------------------------------ completion

    /// The byte offset in `text()` of (line, character).
    fn offset_of(&self, (row, col): (usize, usize)) -> usize {
        let lines = self.area.lines();
        let start: usize = lines[..row.min(lines.len())]
            .iter()
            .map(|line| line.len() + 1)
            .sum();
        let line = lines.get(row).map_or("", String::as_str);
        start + line.char_indices().nth(col).map_or(line.len(), |(i, _)| i)
    }

    /// (line, character) of a byte offset in `text()`.
    fn position_of(&self, offset: usize) -> (usize, usize) {
        let (row, byte) = place(&self.line_starts(), offset);
        let line = &self.area.lines()[row];
        let byte = byte.min(line.len());
        let byte = (0..=byte)
            .rev()
            .find(|b| line.is_char_boundary(*b))
            .unwrap_or(0);
        (row, line[..byte].chars().count())
    }

    /// Asks `complete` at the cursor and opens, refreshes or closes the list. Unless
    /// `on_demand` (Ctrl+Space), only after an identifier character or `.`.
    fn suggest(&mut self, on_demand: bool) {
        let Some(complete) = self.complete.filter(|_| !self.read_only) else {
            self.popup = None;
            return;
        };
        let text = self.text();
        let cursor = self.offset_of(self.area.cursor());
        let after_word = text[..cursor]
            .chars()
            .next_back()
            .is_some_and(|c| is_word(c) || c == '.');
        if !on_demand && !after_word {
            self.popup = None;
            return;
        }
        let found = complete(&text, cursor);
        if found.items.is_empty() || found.replace.end > text.len() {
            self.popup = None;
            return;
        }
        // The item the user was on stays chosen while it is still offered.
        let was = self
            .popup
            .as_ref()
            .and_then(|p| p.items.get(p.selected))
            .map(|item| item.label);
        let selected = was
            .and_then(|label| found.items.iter().position(|item| item.label == label))
            .unwrap_or(0);
        self.popup = Some(Popup {
            replace: found.replace,
            items: found.items,
            selected,
            offset: 0,
            rows: Hit::default(),
        });
    }

    /// Moves the list's choice by `by`, round the ends.
    fn choose(&mut self, by: isize) {
        if let Some(popup) = self.popup.as_mut() {
            let count = popup.items.len() as isize;
            popup.selected = (popup.selected as isize + by).rem_euclid(count.max(1)) as usize;
        }
    }

    /// The chosen item in place of the word; the cursor inside its quotes or parentheses,
    /// or on a handler's empty line. True when the text changed.
    fn accept(&mut self) -> bool {
        let Some(popup) = self.popup.take() else {
            return false;
        };
        let Some(item) = popup.items.get(popup.selected) else {
            return false;
        };
        let text = self.text();
        let range = popup.replace;
        if self.read_only
            || range.start > range.end
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            return false;
        }
        let (row, col) = self.position_of(range.start);
        self.jump(row, col);
        let word = text[range.clone()].chars().count();
        if word > 0 {
            self.area.delete_str(word);
        }
        self.area.insert_str(item.insert);
        let (row, col) = self.position_of(range.start + caret_in(item.insert));
        self.jump(row, col);
        self.refind();
        true
    }

    /// A key while the list is open: Some with the answer when the list took it.
    fn completion_key(&mut self, key: &KeyEvent) -> Option<Option<WidgetEvent>> {
        if !completion_wants(key) {
            return None;
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('p') => self.choose(-1),
            KeyCode::Down | KeyCode::Char('n') => self.choose(1),
            KeyCode::Tab | KeyCode::Enter => {
                return Some(self.accept().then_some(WidgetEvent::Changed));
            }
            _ => self.popup = None,
        }
        Some(None)
    }

    /// The list under the cursor (or over it, short of room), inside `inner`.
    fn draw_completion(&mut self, f: &mut Frame, inner: Rect, theme: &Theme) {
        let Some(cursor) = self.area.rendered_cursor_position() else {
            return;
        };
        let (row, col) = self.area.cursor();
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        if !inner.contains(cursor) {
            return;
        }
        let wanted = popup.items.len().min(COMPLETION_ROWS) as u16;
        let below = inner.bottom().saturating_sub(cursor.y + 1);
        let above = cursor.y - inner.y;
        let (y, h) = if below >= wanted {
            (cursor.y + 1, wanted)
        } else if above >= wanted {
            (cursor.y - wanted, wanted)
        } else if below >= above {
            (cursor.y + 1, below)
        } else {
            (inner.y, above)
        };
        if h == 0 || inner.width < 3 {
            popup.rows.set(Rect::default());
            return;
        }
        let shown = h as usize;
        if popup.selected < popup.offset {
            popup.offset = popup.selected;
        } else if popup.selected >= popup.offset + shown {
            popup.offset = popup.selected + 1 - shown;
        }
        popup.offset = popup.offset.min(popup.items.len().saturating_sub(shown));
        let label_w = popup
            .items
            .iter()
            .map(|i| width(i.label))
            .max()
            .unwrap_or(0);
        let detail_w = popup
            .items
            .iter()
            .map(|i| width(i.detail))
            .max()
            .unwrap_or(0);
        let w = ((1 + label_w + 2 + detail_w + 1) as u16).min(inner.width);
        // The labels under the word typed: back by the word and the list's left margin.
        let line = &self.area.lines()[row];
        let cursor_byte = line.char_indices().nth(col).map_or(line.len(), |(i, _)| i);
        let word_bytes = popup.replace.len().min(cursor_byte);
        let word_w = line
            .get(cursor_byte - word_bytes..cursor_byte)
            .map_or(0, width) as u16;
        let x = cursor
            .x
            .saturating_sub(word_w + 1)
            .max(inner.x)
            .min(inner.right() - w);
        let place = Rect::new(x, y, w, h);
        f.render_widget(Clear, place);
        let inside = w as usize - 2;
        let label_room = label_w.min(inside);
        let detail_room = inside.saturating_sub(label_room + 2);
        let label_fg = theme.field_style().fg.unwrap_or(theme.fg);
        for (n, item) in popup
            .items
            .iter()
            .enumerate()
            .skip(popup.offset)
            .take(shown)
        {
            let base = if n == popup.selected {
                theme.selected_row()
            } else {
                theme.menu_style()
            };
            let label = truncate(item.label, label_room);
            let detail = if detail_room > 0 {
                truncate(item.detail, detail_room)
            } else {
                String::new()
            };
            let gap = label_room.saturating_sub(width(&label)) + 2;
            let mut spans = vec![Span::raw(" "), Span::styled(label, base.fg(label_fg))];
            if !detail.is_empty() {
                spans.push(Span::raw(" ".repeat(gap)));
                spans.push(Span::styled(detail, base.fg(theme.muted)));
            }
            let used = Line::from(spans.clone()).width();
            spans.push(Span::raw(" ".repeat((w as usize).saturating_sub(used))));
            let at = Rect::new(x, y + (n - popup.offset) as u16, w, 1);
            f.render_widget(Paragraph::new(Line::from(spans)).style(base), at);
        }
        popup.rows.set(place);
    }

    /// A click or the wheel on the open list; Some with the answer when it was there.
    fn completion_mouse(&mut self, kind: MouseEventKind, at: Position) -> Option<WidgetEvent> {
        let popup = self.popup.as_mut()?;
        let rows = popup.rows.get();
        if !rows.contains(at) {
            return None;
        }
        match kind {
            MouseEventKind::Down(MouseButton::Left) => {
                popup.selected = popup.offset + (at.y - rows.y) as usize;
                self.accept().then_some(WidgetEvent::Changed)
            }
            MouseEventKind::ScrollDown => {
                self.choose(1);
                Some(WidgetEvent::Pressed)
            }
            MouseEventKind::ScrollUp => {
                self.choose(-1);
                Some(WidgetEvent::Pressed)
            }
            _ => Some(WidgetEvent::Pressed),
        }
    }

    // ------------------------------------------------------------ find

    /// The find box is open.
    pub fn find_open(&self) -> bool {
        self.find.is_some()
    }

    /// The matches of the find box (none while it is closed).
    pub fn match_count(&self) -> usize {
        self.find.as_ref().map_or(0, |find| find.matches.len())
    }

    /// Opens the find box, or gives it the keys again.
    pub fn open_find(&mut self) {
        let find = self.find.get_or_insert_with(|| {
            let mut find = Find::default();
            find.field.placeholder = "find".into();
            find
        });
        find.typing = true;
    }

    /// Closes the find box; the cursor stays where the last match put it.
    pub fn close_find(&mut self) {
        self.find = None;
    }

    /// The find box's query again, after the text or the query changed.
    fn refind(&mut self) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let query = find.field.text().to_string();
        let text = self.area.lines().join("\n");
        let mut starts = Vec::new();
        let mut at = 0;
        for line in self.area.lines() {
            starts.push(at);
            at += line.len() + 1;
        }
        find.matches = find_ranges(&text, &query)
            .into_iter()
            .filter_map(|range| {
                let (line, start) = place(&starts, range.start);
                let (end_line, end) = place(&starts, range.end);
                (end_line == line).then_some((line, start, end))
            })
            .collect();
    }

    /// Goes `by` matches on and puts the cursor on the match.
    fn step(&mut self, by: isize) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.index += by;
        self.reveal_match();
    }

    /// The cursor to the start of the match the user is on.
    fn reveal_match(&mut self) {
        let Some(find) = self.find.as_ref() else {
            return;
        };
        let Some((line, start, _)) = find.current().map(|i| find.matches[i]) else {
            return;
        };
        let column = self.area.lines()[line][..start].chars().count();
        self.jump(line, column);
    }

    /// A key while the find box has the keys; true when it took it.
    fn find_key(&mut self, key: &KeyEvent, event: &Event) -> bool {
        match key.code {
            KeyCode::Enter => {
                let by = if key.modifiers.contains(KeyModifiers::SHIFT) {
                    -1
                } else {
                    1
                };
                self.step(by);
                return true;
            }
            KeyCode::Down => {
                self.step(1);
                return true;
            }
            KeyCode::Up => {
                self.step(-1);
                return true;
            }
            KeyCode::Esc => {
                self.close_find();
                return true;
            }
            // Ctrl+F again: the keys are already here.
            KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => return true,
            _ => {}
        }
        if !find_wants(key) {
            return false;
        }
        let Some(find) = self.find.as_mut() else {
            return false;
        };
        find.field.focused = true;
        if find.field.handle(event) == Some(WidgetEvent::Changed) {
            find.index = 0;
            self.refind();
            self.reveal_match();
        }
        true
    }

    // ------------------------------------------------------------ comment

    /// Ctrl+/: the selection's lines (or the cursor's) commented, or no longer.
    fn toggle_comment(&mut self) -> bool {
        let Some(token) = self.comment else {
            return false;
        };
        if self.read_only {
            return false;
        }
        let text = self.text();
        let starts = self.line_starts();
        let lines = self.area.lines().to_vec();
        let offset = |(row, col): (usize, usize)| -> usize {
            let line = &lines[row];
            let byte = line.char_indices().nth(col).map_or(line.len(), |(i, _)| i);
            starts[row] + byte
        };
        let cursor = offset(self.area.cursor());
        let selection = self
            .area
            .selection_range()
            .map(|(from, to)| (offset(from), offset(to)));
        let range = selection.map_or(cursor..cursor, |(from, to)| from..to);
        let edits = toggle_line_comment(&text, &range, token);
        if edits.is_empty() {
            return false;
        }
        // The edits, last first, so the earlier offsets hold.
        self.area.cancel_selection();
        for (range, insert) in edits.iter().rev() {
            let (row, byte) = place(&starts, range.start);
            let col = lines[row][..byte].chars().count();
            self.area
                .move_cursor(CursorMove::Jump(to_u16(row), to_u16(col)));
            for _ in 0..text[range.clone()].chars().count() {
                self.area.delete_next_char();
            }
            if !insert.is_empty() {
                self.area.insert_str(insert);
            }
        }
        // The cursor and the selection where they were, moved by the edits.
        let text = self.text();
        let starts = self.line_starts();
        let back = |at: usize| -> (usize, usize) {
            let (row, byte) = place(&starts, at.min(text.len()));
            let line = &self.area.lines()[row];
            (row, line[..byte.min(line.len())].chars().count())
        };
        let new_cursor = back(map_offset(cursor, &edits, true));
        match selection {
            Some((from, to)) => {
                let anchor = if cursor == from { to } else { from };
                let anchor = back(map_offset(anchor, &edits, true));
                self.area
                    .move_cursor(CursorMove::Jump(to_u16(anchor.0), to_u16(anchor.1)));
                self.area.start_selection();
            }
            None => self.area.cancel_selection(),
        }
        self.area
            .move_cursor(CursorMove::Jump(to_u16(new_cursor.0), to_u16(new_cursor.1)));
        true
    }

    /// The owner's marks with the find box's over them, as the textarea's custom
    /// highlights. Its highlighter stacks styles only when ranges nest, so the marks are
    /// cut into pieces that do not overlap, each line on its own.
    fn paint(&mut self, theme: &Theme) {
        self.area.clear_custom_highlight();
        let code = CodeTheme::for_theme(theme);
        let mut finds: Vec<Mark> = Vec::new();
        if let Some(find) = &self.find {
            let current = find.current();
            for (i, (line, start, end)) in find.matches.iter().copied().enumerate() {
                let style = if current == Some(i) {
                    code.search_match_selected
                } else {
                    code.search_match
                };
                finds.push(((line, start), (line, end), style));
            }
        }
        let lines = self.area.lines();
        let mut pieces: Vec<Mark> = Vec::new();
        for &((start_row, start), (end_row, end), style) in &self.marks {
            let rows = lines
                .iter()
                .enumerate()
                .skip(start_row)
                .take((end_row + 1).saturating_sub(start_row));
            for (row, text) in rows {
                let from = if row == start_row { start } else { 0 };
                let to = if row == end_row { end } else { text.len() };
                let mut segments = vec![(from, to)];
                for &((line, f_from), (_, f_to), _) in &finds {
                    if line != row {
                        continue;
                    }
                    segments = segments
                        .into_iter()
                        .flat_map(|(a, b)| {
                            let mut out = Vec::new();
                            if a < f_from.min(b) {
                                out.push((a, f_from.min(b)));
                            }
                            if f_to.max(a) < b {
                                out.push((f_to.max(a), b));
                            }
                            out
                        })
                        .collect();
                }
                for (a, b) in segments {
                    if a < b {
                        pieces.push(((row, a), (row, b), style));
                    }
                }
            }
        }
        for (start, end, style) in pieces.into_iter().chain(finds) {
            self.area.custom_highlight((start, end), style, 1);
        }
    }

    /// Where the editor was last drawn, its border included.
    pub fn rect(&self) -> Rect {
        self.hit.get()
    }

    pub fn draw(&mut self, f: &mut Frame, area: Rect, theme: &Theme) {
        self.hit.set(area);
        let border = if self.focused {
            theme.focused_border()
        } else {
            theme.strong_border()
        };
        let block = Block::new()
            .borders(Borders::ALL)
            .border_style(border)
            .style(theme.field_style());
        let inner = block.inner(area);
        f.render_widget(block, area);
        self.area.set_style(theme.field_style());
        self.area.set_line_number_style(theme.dim_text());
        self.area.set_selection_style(theme.selected_row());
        self.area.set_placeholder_text(self.placeholder.clone());
        self.area.set_placeholder_style(theme.placeholder());
        self.area.set_wrap_mode(if self.wrap {
            WrapMode::Word
        } else {
            WrapMode::None
        });
        self.paint(theme);
        f.render_widget(&self.area, inner);
        if !self.focused {
            if let Some(find) = self.find.as_mut() {
                find.typing = false;
            }
        }
        let typing = self.find.as_ref().is_some_and(|find| find.typing);
        if self.focused && !typing {
            if let Some(at) = self.area.rendered_cursor_position() {
                f.set_cursor_position(at);
            }
        }
        self.draw_find(f, area, theme);
        if !self.focused || typing {
            self.popup = None;
        }
        self.draw_completion(f, inner, theme);
    }

    /// The find box on the top border, at the right: the field, the count, `▲ ▾ ✗`.
    fn draw_find(&mut self, f: &mut Frame, area: Rect, theme: &Theme) {
        let focused = self.focused;
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let count = find.matches.len();
        let query = find.field.text().to_string();
        let status = if query.is_empty() {
            String::new()
        } else {
            let total = if count >= MAX_FIND_MATCHES {
                format!("{MAX_FIND_MATCHES}+")
            } else {
                count.to_string()
            };
            format!("{}/{total}", find.current().map_or(0, |i| i + 1))
        };
        let failing = !query.is_empty() && count == 0;
        let status_w = width(&status) as u16;
        // A corner each side, a space before the field; field, space, count, space, ▲ ▾ ✗.
        let room = area.width.saturating_sub(4);
        let w = (FIND_FIELD + 1 + status_w + 1 + 5).min(room);
        if w < 12 || area.height == 0 {
            return;
        }
        let x = area.right() - 2 - w;
        let field_w = w.saturating_sub(status_w + 7).max(1);
        f.render_widget(
            Paragraph::new(" ".repeat(w as usize + 2)).style(theme.field_style()),
            Rect::new(x - 1, area.y, w + 2, 1),
        );
        find.field.focused = focused && find.typing;
        find.field.draw(f, Rect::new(x, area.y, field_w, 1), theme);
        let mut cx = x + field_w + 1;
        let status_style = if failing {
            theme.err_text()
        } else {
            theme.dim_text()
        };
        f.render_widget(
            Paragraph::new(Span::styled(status, status_style)),
            Rect::new(cx, area.y, status_w, 1),
        );
        cx += status_w + 1;
        let step_style = if count > 0 {
            theme.muted_text()
        } else {
            theme.dim_text().add_modifier(Modifier::DIM)
        };
        for (glyph, hit, style) in [
            ("▲", &find.previous, step_style),
            ("▾", &find.next, step_style),
            ("✗", &find.close, theme.muted_text()),
        ] {
            let rect = Rect::new(cx, area.y, 1, 1);
            f.render_widget(Paragraph::new(Span::styled(glyph, style)), rect);
            hit.set(rect);
            cx += 2;
        }
    }

    /// True for a key the editor takes while focused, so the owner neither walks the
    /// Escape chain nor runs a list's or the window's key with it. Tab, Shift+Tab and
    /// the Ctrl and Alt keys that are not editing keys are the owner's.
    pub fn wants(&self, key: &KeyEvent) -> bool {
        if self.find.as_ref().is_some_and(|find| find.typing) {
            return find_wants(key);
        }
        if self.popup.is_some() && completion_wants(key) {
            return true;
        }
        if self.complete.is_some() && is_ctrl_space(key) {
            return true;
        }
        match op(key) {
            Some(Op::Comment) => self.comment.is_some(),
            other => other.is_some(),
        }
    }

    /// `Changed` when the text changed (the new text is `text()`), `Pressed` on a click
    /// on the editor (the owner gives it the focus). Keys and pastes reach it only while
    /// it is focused; a key it does not take answers `None` and is the owner's, as is a
    /// key it takes without a change (see `wants`).
    pub fn handle(&mut self, event: &Event) -> Option<WidgetEvent> {
        if let Event::Mouse(mouse) = event {
            let at = Position::new(mouse.column, mouse.row);
            if !self.hit.contains(at) {
                return None;
            }
            if let Some(answer) = self.completion_mouse(mouse.kind, at) {
                return Some(answer);
            }
            if !matches!(mouse.kind, MouseEventKind::Moved) {
                self.popup = None;
            }
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                if let Some(answer) = self.find_click(event, at) {
                    return Some(answer);
                }
                if let Some(find) = self.find.as_mut() {
                    find.typing = false;
                }
            }
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    self.area.cancel_selection();
                    if let Some((line, column)) = self.area.cursor_at_position(at) {
                        self.jump(line, column);
                    }
                    return Some(WidgetEvent::Pressed);
                }
                MouseEventKind::Drag(MouseButton::Left) => {
                    if let Some((line, column)) = self.area.cursor_at_position(at) {
                        if !self.area.is_selecting() {
                            self.area.start_selection();
                        }
                        self.area.move_cursor(CursorMove::Jump(
                            u16::try_from(line).unwrap_or(u16::MAX),
                            u16::try_from(column).unwrap_or(u16::MAX),
                        ));
                    }
                }
                MouseEventKind::ScrollDown => {
                    self.area.input(Input {
                        key: Key::MouseScrollDown,
                        ..Input::default()
                    });
                }
                MouseEventKind::ScrollUp => {
                    self.area.input(Input {
                        key: Key::MouseScrollUp,
                        ..Input::default()
                    });
                }
                _ => {}
            }
            return None;
        }
        if !self.focused {
            return None;
        }
        if let Event::Paste(text) = event {
            self.popup = None;
            if let Some(find) = self.find.as_mut().filter(|find| find.typing) {
                find.field.focused = true;
                if find.field.handle(event) == Some(WidgetEvent::Changed) {
                    find.index = 0;
                    self.refind();
                    self.reveal_match();
                }
                return None;
            }
            return self.insert(text).then_some(WidgetEvent::Changed);
        }
        let key = key(event)?;
        if self.find.as_ref().is_some_and(|find| find.typing) {
            self.find_key(key, event);
            return None;
        }
        // The open list takes its keys; any other closes it and goes to the text, after
        // which the list follows the edit.
        let was_open = self.popup.is_some();
        if was_open {
            if let Some(answer) = self.completion_key(key) {
                return answer;
            }
            self.popup = None;
        }
        if self.complete.is_some() && is_ctrl_space(key) {
            self.suggest(true);
            return None;
        }
        let op = op(key)?;
        let changed = self.apply(op, key.modifiers.contains(KeyModifiers::SHIFT));
        if changed {
            self.refind();
            if self.complete.is_some() && (was_open || matches!(op, Op::Char(_))) {
                self.suggest(false);
            }
        }
        changed.then_some(WidgetEvent::Changed)
    }

    /// A click on the find box: the field takes the keys, ▲ ▾ step, ✗ closes. `Pressed`
    /// so the owner gives the editor the focus.
    fn find_click(&mut self, event: &Event, at: Position) -> Option<WidgetEvent> {
        let find = self.find.as_mut()?;
        if find.previous.contains(at) {
            self.step(-1);
        } else if find.next.contains(at) {
            self.step(1);
        } else if find.close.contains(at) {
            self.close_find();
        } else if find.field.handle(event).is_some() {
            find.typing = true;
        } else {
            return None;
        }
        Some(WidgetEvent::Pressed)
    }

    /// Runs one editing operation; true when the text changed.
    fn apply(&mut self, op: Op, shift: bool) -> bool {
        let area = &mut self.area;
        if let Op::Move(to) = op {
            if shift {
                if !area.is_selecting() {
                    area.start_selection();
                }
            } else {
                area.cancel_selection();
            }
            area.move_cursor(to);
            return false;
        }
        match op {
            Op::Page(down) => {
                area.input(Input {
                    key: if down { Key::PageDown } else { Key::PageUp },
                    shift,
                    ..Input::default()
                });
                false
            }
            Op::SelectAll => {
                area.select_all();
                false
            }
            Op::Escape => false,
            Op::Find => {
                self.open_find();
                if let Some(find) = self.find.as_mut() {
                    find.field.focused = true;
                }
                self.refind();
                false
            }
            Op::Comment => self.toggle_comment(),
            _ if self.read_only => false,
            Op::Char(c) => {
                area.insert_char(c);
                true
            }
            Op::Newline => {
                area.insert_newline();
                true
            }
            Op::Backspace => area.delete_char(),
            Op::Delete => area.delete_next_char(),
            Op::DeleteWord => area.delete_word(),
            Op::DeleteNextWord => area.delete_next_word(),
            Op::DeleteToHead => area.delete_line_by_head(),
            Op::Undo => area.undo(),
            Op::Redo => area.redo(),
            Op::Cut => {
                let cut = area.cut();
                if cut {
                    // The terminal may refuse the clipboard; the cut still happens.
                    let _ = super::clipboard::copy(&area.yank_text());
                }
                cut
            }
            Op::Move(_) => false,
        }
    }
}

/// What a key does in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Char(char),
    Newline,
    Backspace,
    Delete,
    DeleteWord,
    DeleteNextWord,
    DeleteToHead,
    Move(CursorMove),
    Page(bool),
    SelectAll,
    Undo,
    Redo,
    Cut,
    Escape,
    Find,
    Comment,
}

fn op(key: &KeyEvent) -> Option<Op> {
    let m = key.modifiers;
    let ctrl = m.contains(KeyModifiers::CONTROL);
    let alt = m.contains(KeyModifiers::ALT);
    let plain = !ctrl && !alt;
    Some(match key.code {
        KeyCode::Esc if plain => Op::Escape,
        KeyCode::Char(c) if plain => Op::Char(c),
        KeyCode::Enter if plain => Op::Newline,
        KeyCode::Backspace if plain => Op::Backspace,
        KeyCode::Backspace if alt && !ctrl => Op::DeleteWord,
        KeyCode::Backspace if ctrl && !alt => Op::DeleteToHead,
        KeyCode::Delete if plain => Op::Delete,
        KeyCode::Delete if alt && !ctrl => Op::DeleteNextWord,
        KeyCode::Left if plain => Op::Move(CursorMove::Back),
        KeyCode::Right if plain => Op::Move(CursorMove::Forward),
        KeyCode::Left => Op::Move(CursorMove::WordBack),
        KeyCode::Right => Op::Move(CursorMove::WordForward),
        KeyCode::Char('b') if alt && !ctrl => Op::Move(CursorMove::WordBack),
        KeyCode::Char('f') if alt && !ctrl => Op::Move(CursorMove::WordForward),
        KeyCode::Up if plain => Op::Move(CursorMove::Up),
        KeyCode::Down if plain => Op::Move(CursorMove::Down),
        KeyCode::Up if ctrl => Op::Move(CursorMove::Top),
        KeyCode::Down if ctrl => Op::Move(CursorMove::Bottom),
        KeyCode::Home if ctrl => Op::Move(CursorMove::Jump(0, 0)),
        KeyCode::End if ctrl => Op::Move(CursorMove::Jump(u16::MAX, u16::MAX)),
        KeyCode::Home => Op::Move(CursorMove::Head),
        KeyCode::End => Op::Move(CursorMove::End),
        KeyCode::PageUp => Op::Page(false),
        KeyCode::PageDown => Op::Page(true),
        KeyCode::Char('a' | 'A') if ctrl && !alt => Op::SelectAll,
        KeyCode::Char('z') if ctrl && !alt && !m.contains(KeyModifiers::SHIFT) => Op::Undo,
        KeyCode::Char('z' | 'Z') if ctrl && !alt => Op::Redo,
        KeyCode::Char('y') if ctrl && !alt => Op::Redo,
        KeyCode::Char('x') if ctrl && !alt => Op::Cut,
        KeyCode::Char('f') if ctrl && !alt => Op::Find,
        KeyCode::Char('/') if ctrl && !alt => Op::Comment,
        _ => return None,
    })
}

/// The keys the find box's field takes: its editing keys and steps, Esc, Ctrl+F. Tab and
/// the window's keys go on to the owner.
fn find_wants(key: &KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Enter
        | KeyCode::Esc
        | KeyCode::Up
        | KeyCode::Down
        | KeyCode::Left
        | KeyCode::Right
        | KeyCode::Home
        | KeyCode::End
        | KeyCode::Backspace
        | KeyCode::Delete => true,
        KeyCode::Char('f') => !alt,
        KeyCode::Char(_) => !ctrl && !alt,
        _ => false,
    }
}

/// The keys the open completion list takes: Up, Down, Ctrl+P, Ctrl+N, Tab, Enter, Esc.
fn completion_wants(key: &KeyEvent) -> bool {
    let m = key.modifiers;
    let plain = m.is_empty();
    let ctrl_only = m == KeyModifiers::CONTROL;
    match key.code {
        KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::Enter | KeyCode::Esc => plain,
        KeyCode::Char('p' | 'n') => ctrl_only,
        _ => false,
    }
}

/// Ctrl+Space, which legacy terminals send as NUL and crossterm reads as Ctrl+' '.
fn is_ctrl_space(key: &KeyEvent) -> bool {
    key.code == KeyCode::Char(' ') && key.modifiers == KeyModifiers::CONTROL
}

/// A character of a script's identifier, as `script_completion` reads one.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Where the cursor goes in an accepted insert, in bytes from its start: a handler's empty
/// line, inside the first `("`, or inside a closing `()`; otherwise after it.
fn caret_in(insert: &str) -> usize {
    if insert.contains('\n') {
        let mut at = 0;
        for line in insert.split('\n') {
            if line.trim().is_empty() {
                return at + line.len();
            }
            at += line.len() + 1;
        }
    }
    if let Some(i) = insert.find("(\"") {
        return i + 2;
    }
    if insert.ends_with("()") {
        return insert.len() - 1;
    }
    insert.len()
}

/// Every case-insensitive occurrence of `query` in `text` as byte ranges, none
/// overlapping, at most `MAX_FIND_MATCHES`: `find_all` of `views/code_view.rs`.
fn find_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    if query.is_ascii() {
        let needle = query.as_bytes();
        let hay = text.as_bytes();
        let mut i = 0;
        while i + needle.len() <= hay.len() && found.len() < MAX_FIND_MATCHES {
            if hay[i..i + needle.len()].eq_ignore_ascii_case(needle) {
                found.push(i..i + needle.len());
                i += needle.len();
            } else {
                i += 1;
            }
        }
        return found;
    }
    // Lower-casing can change the length of a few characters; then nothing is marked.
    let haystack = text.to_lowercase();
    if haystack.len() != text.len() {
        return found;
    }
    let needle = query.to_lowercase();
    let mut from = 0;
    while let Some(at) = haystack[from..].find(&needle) {
        if found.len() == MAX_FIND_MATCHES {
            break;
        }
        found.push(from + at..from + at + needle.len());
        from += at + needle.len();
    }
    found
}

fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// (line, byte in the line) of byte `offset` of the text whose lines start at `starts`.
fn place(starts: &[usize], offset: usize) -> (usize, usize) {
    let line = starts.partition_point(|s| *s <= offset).saturating_sub(1);
    (line, offset - starts.get(line).copied().unwrap_or(0))
}

/// One edit of the text: the byte range it replaces and what goes there.
type TextEdit = (Range<usize>, String);

/// The lines a selection touches: from the start of its first line to the end of its
/// last. A selection ending at the start of a line leaves that line out, as CodeMirror
/// does. The app's `line_block`.
fn line_block(text: &str, selection: &Range<usize>) -> Range<usize> {
    let start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    let mut end_at = selection.end;
    if selection.end > selection.start && text[..selection.end].ends_with('\n') {
        end_at -= 1;
    }
    let end = text[end_at..].find('\n').map_or(text.len(), |i| end_at + i);
    start..end.max(start)
}

/// `toggleLineComment`, the app's `toggle_line_comment`: with every non-blank line of the
/// selection commented, the token (and one space after it) goes; otherwise the token and
/// a space go in at the smallest indentation of those lines.
fn toggle_line_comment(text: &str, selection: &Range<usize>, token: &str) -> Vec<TextEdit> {
    let block = line_block(text, selection);
    let mut lines = Vec::new();
    let mut at = block.start;
    for line in text[block.clone()].split('\n') {
        lines.push((at, line));
        at += line.len() + 1;
    }
    let filled: Vec<(usize, &str)> = lines
        .iter()
        .copied()
        .filter(|(_, line)| !line.trim().is_empty())
        .collect();
    // A single blank line takes a comment too.
    let filled = if filled.is_empty() {
        lines[..1].to_vec()
    } else {
        filled
    };
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let commented = filled
        .iter()
        .all(|(_, line)| line[indent(line)..].starts_with(token));
    if commented && !filled.iter().all(|(_, line)| line.trim().is_empty()) {
        filled
            .iter()
            .map(|(start, line)| {
                let from = start + indent(line);
                let rest = &line[indent(line) + token.len()..];
                let len = token.len() + usize::from(rest.starts_with(' '));
                (from..from + len, String::new())
            })
            .collect()
    } else {
        let column = filled
            .iter()
            .map(|(_, line)| indent(line))
            .min()
            .unwrap_or(0);
        filled
            .iter()
            .map(|(start, _)| (start + column..start + column, format!("{token} ")))
            .collect()
    }
}

/// Where `offset` lands once `edits` (in order, not overlapping) are made; the app's
/// `map_offset`.
fn map_offset(offset: usize, edits: &[TextEdit], after: bool) -> usize {
    let mut shift: isize = 0;
    for (range, text) in edits {
        let grows = text.len() as isize - range.len() as isize;
        if range.end < offset || (range.end == offset && (after || !range.is_empty())) {
            shift += grows;
        } else if range.start < offset {
            shift -= (offset - range.start) as isize;
        }
    }
    (offset as isize + shift).max(0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{click_at, press, press_with, render, theme};

    fn typed(editor: &mut Editor, text: &str) {
        for ch in text.chars() {
            let code = if ch == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(ch)
            };
            editor.handle(&press(code));
        }
    }

    fn focused(text: &str) -> Editor {
        let mut editor = Editor::new(text);
        editor.focused = true;
        editor
    }

    #[test]
    fn typing_edits_and_the_text_keeps_its_newlines() {
        let mut editor = focused("");
        typed(&mut editor, "{\n  \"a\": 1\n}\n");
        assert_eq!(editor.text(), "{\n  \"a\": 1\n}\n");
        assert_eq!(
            editor.handle(&press(KeyCode::Backspace)),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(editor.text(), "{\n  \"a\": 1\n}");
        // Moves change nothing and answer nothing.
        assert_eq!(editor.handle(&press(KeyCode::Up)), None);
        assert!(editor.wants(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
    }

    #[test]
    fn tab_and_the_window_keys_are_the_owners() {
        let mut editor = focused("a");
        for (code, modifiers) in [
            (KeyCode::Tab, KeyModifiers::NONE),
            (KeyCode::BackTab, KeyModifiers::SHIFT),
            (KeyCode::Char('s'), KeyModifiers::CONTROL),
            (KeyCode::Char('k'), KeyModifiers::CONTROL),
            (KeyCode::Char('c'), KeyModifiers::CONTROL),
            (KeyCode::Char('q'), KeyModifiers::CONTROL),
            (KeyCode::Char('s'), KeyModifiers::ALT),
        ] {
            assert!(!editor.wants(&KeyEvent::new(code, modifiers)), "{code:?}");
            assert_eq!(editor.handle(&press_with(code, modifiers)), None);
        }
        assert_eq!(editor.text(), "a");
        // Escape stays in the editor.
        assert!(editor.wants(&KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        // Ctrl+/ is the owner's unless it gives the editor a comment token.
        let slash = KeyEvent::new(KeyCode::Char('/'), KeyModifiers::CONTROL);
        assert!(!editor.wants(&slash));
        assert!(Editor::new("").comment("//").wants(&slash));
    }

    #[test]
    fn ctrl_f_finds_steps_both_ways_and_esc_closes() {
        let t = theme();
        let mut editor = focused("one Two\nthree two\ntwo");
        let ctrl_f = press_with(KeyCode::Char('f'), KeyModifiers::CONTROL);
        assert!(editor.wants(&KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL)));
        assert_eq!(editor.handle(&ctrl_f), None);
        assert!(editor.find_open());
        // Typing goes to the box, not the text.
        typed(&mut editor, "two");
        assert_eq!(editor.text(), "one Two\nthree two\ntwo");
        assert_eq!(editor.match_count(), 3);
        assert_eq!(editor.cursor(), (0, 4));
        let out = render(40, 5, |f| editor.draw(f, Rect::new(0, 0, 40, 5), &t));
        assert!(out.lines().next().unwrap().contains("1/3 ▲ ▾ ✗"), "{out}");
        editor.handle(&press(KeyCode::Enter));
        assert_eq!(editor.cursor(), (1, 6));
        editor.handle(&press(KeyCode::Down));
        assert_eq!(editor.cursor(), (2, 0));
        editor.handle(&press(KeyCode::Down));
        assert_eq!(editor.cursor(), (0, 4), "round the end");
        editor.handle(&press_with(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(editor.cursor(), (2, 0));
        editor.handle(&press(KeyCode::Up));
        assert_eq!(editor.cursor(), (1, 6));
        // Tab is the owner's while the box has the keys.
        assert!(!editor.wants(&KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
        // Nothing found: the count says so.
        typed(&mut editor, "x");
        assert_eq!(editor.match_count(), 0);
        let out = render(40, 5, |f| editor.draw(f, Rect::new(0, 0, 40, 5), &t));
        assert!(out.lines().next().unwrap().contains("0/0"), "{out}");
        editor.handle(&press(KeyCode::Esc));
        assert!(!editor.find_open());
        // The keys are the text's again.
        typed(&mut editor, "!");
        assert!(editor.text().contains('!'));
    }

    #[test]
    fn the_find_box_follows_edits_and_its_buttons_click() {
        let t = theme();
        let mut editor = focused("ab ab");
        editor.handle(&press_with(KeyCode::Char('f'), KeyModifiers::CONTROL));
        typed(&mut editor, "ab");
        assert_eq!(editor.match_count(), 2);
        // A click in the text gives the keys back to the text; the box stays.
        render(30, 4, |f| editor.draw(f, Rect::new(0, 0, 30, 4), &t));
        assert_eq!(editor.handle(&click_at(5, 1)), Some(WidgetEvent::Pressed));
        assert!(editor.find_open());
        editor.handle(&press(KeyCode::End));
        typed(&mut editor, " ab");
        assert_eq!(editor.match_count(), 3);
        // ✗ closes it.
        let out = render(30, 4, |f| editor.draw(f, Rect::new(0, 0, 30, 4), &t));
        let first = out.lines().next().unwrap();
        // The rendered rows are quoted: one column before the first.
        let close = first.chars().position(|c| c == '✗').unwrap() as u16 - 1;
        assert_eq!(
            editor.handle(&click_at(close, 0)),
            Some(WidgetEvent::Pressed)
        );
        assert!(!editor.find_open());
    }

    #[test]
    fn ctrl_slash_toggles_line_comments_on_the_selected_lines() {
        let mut editor = focused("function a() {\n  return 1;\n}").comment("//");
        let slash = press_with(KeyCode::Char('/'), KeyModifiers::CONTROL);
        // The cursor's line.
        editor.jump(1, 4);
        assert_eq!(editor.handle(&slash), Some(WidgetEvent::Changed));
        assert_eq!(editor.text(), "function a() {\n  // return 1;\n}");
        assert_eq!(editor.cursor(), (1, 7));
        assert_eq!(editor.handle(&slash), Some(WidgetEvent::Changed));
        assert_eq!(editor.text(), "function a() {\n  return 1;\n}");
        // A selection over all lines: each at the smallest indentation.
        editor.handle(&press_with(KeyCode::Char('a'), KeyModifiers::CONTROL));
        editor.handle(&slash);
        assert_eq!(editor.text(), "// function a() {\n//   return 1;\n// }");
        editor.handle(&slash);
        assert_eq!(editor.text(), "function a() {\n  return 1;\n}");
        // Without a token, or read-only, nothing.
        let mut plain = focused("x");
        assert_eq!(plain.handle(&slash), None);
        let mut locked = focused("x").comment("//").read_only(true);
        assert_eq!(locked.handle(&slash), None);
        assert_eq!(locked.text(), "x");
    }

    #[test]
    fn ranges_are_byte_offsets_cut_by_lines() {
        let mut editor = Editor::new("·1\nab");
        let style = Style::new().fg(ratatui::style::Color::Red);
        // `·` takes two bytes: 0..3 is `·1`, 2..5 runs into the next line.
        editor.set_ranges([(2..5, style)]);
        assert_eq!(editor.marks, vec![((0, 2), (1, 1), style)]);
        let t = theme();
        let out = render(12, 4, |f| editor.draw(f, Rect::new(0, 0, 12, 4), &t));
        assert!(out.contains("·1"), "{out}");
    }

    #[test]
    fn a_paste_goes_in_at_the_cursor_over_the_selection() {
        let mut editor = focused("ab");
        editor.jump(0, 1);
        assert_eq!(
            editor.handle(&Event::Paste("1\r\n2".into())),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(editor.text(), "a1\n2b");
        editor.handle(&press_with(KeyCode::Char('a'), KeyModifiers::CONTROL));
        editor.handle(&Event::Paste("x".into()));
        assert_eq!(editor.text(), "x");
        // Not focused: the paste is someone else's.
        editor.focused = false;
        assert_eq!(editor.handle(&Event::Paste("y".into())), None);
    }

    #[test]
    fn shift_selects_and_undo_takes_it_back() {
        let mut editor = focused("hello world");
        editor.handle(&press_with(KeyCode::End, KeyModifiers::SHIFT));
        typed(&mut editor, "bye");
        assert_eq!(editor.text(), "bye");
        editor.handle(&press_with(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_ne!(editor.text(), "bye");
        editor.handle(&press_with(
            KeyCode::Char('Z'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        ));
        assert_eq!(editor.text(), "bye");
    }

    #[test]
    fn a_read_only_editor_moves_but_does_not_edit() {
        let mut editor = focused("[1, 2]").read_only(true);
        assert_eq!(editor.handle(&press(KeyCode::Char('x'))), None);
        assert_eq!(editor.handle(&Event::Paste("y".into())), None);
        editor.handle(&press(KeyCode::End));
        assert_eq!(editor.cursor(), (0, 6));
        assert_eq!(editor.text(), "[1, 2]");
    }

    #[test]
    fn set_text_keeps_the_cursor_for_the_same_text() {
        let mut editor = focused("abc");
        editor.jump(0, 2);
        editor.set_text("abc");
        assert_eq!(editor.cursor(), (0, 2));
        editor.set_text("other");
        assert_eq!(editor.cursor(), (0, 0));
        assert_eq!(editor.text(), "other");
    }

    #[test]
    fn the_editor_draws_with_numbers_a_focus_border_and_a_placeholder() {
        let t = theme();
        let mut editor = focused("{\n  \"ok\": true\n}").placeholder("Type here");
        let out = render(24, 5, |f| editor.draw(f, Rect::new(0, 0, 24, 5), &t));
        insta::assert_snapshot!(out);
        let mut empty = Editor::new("").placeholder("Type here");
        let out = render(24, 3, |f| empty.draw(f, Rect::new(0, 0, 24, 3), &t));
        assert!(out.contains("Type here"), "{out}");
    }

    fn completing(text: &str) -> Editor {
        let mut editor = focused(text).completion(reroute_logic::script_completion::complete);
        editor.handle(&press_with(KeyCode::End, KeyModifiers::CONTROL));
        editor
    }

    #[test]
    fn the_cursor_lands_inside_quotes_parentheses_or_the_handlers_empty_line() {
        assert_eq!(caret_in("get(\"\")"), 5);
        assert_eq!(caret_in("set(\"\", )"), 5);
        assert_eq!(caret_in("clear()"), 6);
        assert_eq!(caret_in("store"), 5);
        let handler = "async function onRequest(context, url, request) {\n  \n  return request;\n}";
        assert_eq!(
            &handler[..caret_in(handler)],
            "async function onRequest(context, url, request) {\n  "
        );
    }

    #[test]
    fn without_a_completer_nothing_opens() {
        let mut editor = focused("");
        typed(&mut editor, "reroute.");
        assert!(!editor.completion_open());
        let space = press_with(KeyCode::Char(' '), KeyModifiers::CONTROL);
        assert!(!editor.wants(&KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL)));
        editor.handle(&space);
        assert!(!editor.completion_open());
    }

    #[test]
    fn typing_opens_the_list_and_tab_takes_the_item_in_place_of_the_word() {
        let mut editor = completing("x\n");
        typed(&mut editor, "reroute.store.inc");
        assert!(editor.completion_open());
        assert_eq!(editor.completion_choice(), Some("increment"));
        assert_eq!(
            editor.handle(&press(KeyCode::Tab)),
            Some(WidgetEvent::Changed)
        );
        assert!(!editor.completion_open());
        assert_eq!(editor.text(), "x\nreroute.store.increment(\"\")");
        assert_eq!(editor.cursor(), (1, 25));
        // One undo takes the insert back, the next the word.
        editor.handle(&press_with(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(editor.text(), "x\nreroute.store.");
    }

    #[test]
    fn a_space_or_a_move_closes_the_list_and_backspace_refreshes_it() {
        let mut editor = completing("");
        typed(&mut editor, "re");
        assert!(editor.completion_open());
        typed(&mut editor, "q");
        assert_eq!(editor.completion_choice(), Some("request"));
        editor.handle(&press(KeyCode::Backspace));
        assert!(editor.completion_open());
        typed(&mut editor, " ");
        assert!(!editor.completion_open());
        typed(&mut editor, "co");
        assert!(editor.completion_open());
        editor.handle(&press(KeyCode::Left));
        assert!(!editor.completion_open());
        // Ctrl+Space opens it anywhere, here on everything at the top.
        editor.handle(&press(KeyCode::End));
        typed(&mut editor, " ");
        editor.handle(&press_with(KeyCode::Char(' '), KeyModifiers::CONTROL));
        assert_eq!(editor.completion_choice(), Some("reroute"));
        // A window key closes it and stays the owner's.
        assert_eq!(
            editor.handle(&press_with(KeyCode::Char('k'), KeyModifiers::CONTROL)),
            None
        );
        assert!(!editor.completion_open());
    }

    #[test]
    fn the_list_stays_inside_the_editor_and_goes_over_the_cursor_at_the_bottom() {
        let t = theme();
        let mut editor = completing("\n\n\n\n\n\n\n\n\n");
        typed(&mut editor, "reroute.store.");
        assert!(editor.completion_open());
        let out = render(30, 12, |f| editor.draw(f, Rect::new(0, 0, 30, 12), &t));
        let rows: Vec<&str> = out.lines().collect();
        // The cursor's line is the last; the seven methods are over it, inside the box.
        let get = rows
            .iter()
            .position(|r| r.contains(" get "))
            .expect("listed");
        let clear = rows
            .iter()
            .position(|r| r.contains(" clear "))
            .expect("listed");
        assert!(get >= 1 && clear == get + 6, "{out}");
        assert!(rows[clear + 1].contains("reroute.store."), "{out}");
        for row in &rows[1..rows.len() - 1] {
            assert!(
                row.trim_matches('"').starts_with('│') && row.trim_matches('"').ends_with('│'),
                "{out}"
            );
        }
        assert!(out.contains('…'), "the details are clipped: {out}");
    }

    #[test]
    fn a_click_on_an_item_takes_it() {
        let t = theme();
        let mut editor = completing("");
        typed(&mut editor, "console.");
        render(40, 10, |f| editor.draw(f, Rect::new(0, 0, 40, 10), &t));
        let rows = editor.popup.as_ref().unwrap().rows.get();
        assert_eq!(
            editor.handle(&click_at(rows.x + 1, rows.y + 2)),
            Some(WidgetEvent::Changed)
        );
        assert_eq!(editor.text(), "console.warn()");
        assert_eq!(editor.cursor(), (0, 13));
    }

    #[test]
    fn a_click_places_the_cursor_and_presses() {
        let t = theme();
        let mut editor = Editor::new("one\ntwo\nthree");
        render(20, 6, |f| editor.draw(f, Rect::new(0, 0, 20, 6), &t));
        // Line two, after the border and the number gutter.
        let inner_x = editor.area.cursor_at_position(Position::new(5, 2));
        assert!(inner_x.is_some());
        assert_eq!(editor.handle(&click_at(5, 2)), Some(WidgetEvent::Pressed));
        assert_eq!(editor.cursor().0, 1);
        assert_eq!(editor.handle(&click_at(30, 2)), None);
    }
}
