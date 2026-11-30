//! `crates/proxyboy-app/src/views/inspector/json_tree.rs` (`src/components/JsonTree.tsx`):
//! a JSON body as a tree that opens and closes.
//!
//! The nodes are flattened into the rows that are open (ARCHITECTURE.md D9) and only the
//! rows in view are drawn, so a ten-thousand-item answer is cheap. What the user opened,
//! closed or extended is kept by a node's path, as the app keeps it: it carries over to
//! another flow's body with a node at the same path, and it is forgotten for a node that
//! is no longer drawn and when the tree is not shown at all (`unmount`).
//!
//! In the app every container is a button (Tab reaches it, Enter or Space toggles it, a
//! click too) and `Show 100 more of 250` is one. Here the tree is one stop with a
//! selected row: Up and Down (and `j k g G ^d ^u`, PLAN.md decision 3) move it, Enter
//! and Space press it, Right opens a closed node and Left closes an open one (or goes to
//! its parent). The selected row is marked while the tree has the focus, as the app's
//! `focus-visible:bg-hover`. A long value is clipped with `…` rather than wrapped (D7).

use std::collections::{HashMap, HashSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use serde_json::Value;

use super::{truncate, width};
use crate::theme::Theme;
use proxyboy_logic::format::pretty_json;
use proxyboy_logic::json_diff::scalar_json;

/// Large arrays come in pages so a 10k-item answer does not freeze the view.
pub const PAGE: usize = 100;
/// `paddingLeft: depth * 14` in columns.
const INDENT: usize = 2;
/// The rows the wheel moves.
const WHEEL: isize = 3;

/// A node's place in the document: the keys and indices from the root.
type Path = Vec<String>;

#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    /// An object or array: `{3}` or `[3]`.
    Container { open: bool, summary: String },
    /// A string, number, boolean or null.
    Leaf { text: String, string: bool },
    /// `Show 100 more of 250` under a container cut at its limit.
    More { shown: usize, total: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    path: Path,
    pub depth: usize,
    /// None for the root.
    pub name: Option<String>,
    pub kind: RowKind,
}

fn summary(value: &Value) -> Option<String> {
    match value {
        Value::Array(items) => Some(format!("[{}]", items.len())),
        Value::Object(members) => Some(format!("{{{}}}", members.len())),
        _ => None,
    }
}

/// `String(value)` for a leaf; a string without its quotes.
fn leaf_text(value: &Value) -> (String, bool) {
    match value {
        Value::String(text) => (text.clone(), true),
        other => (scalar_json(other), false),
    }
}

/// The text parsed as `JSON.parse` would give it: an object lists its array-index keys
/// first, in numeric order, which `pretty_json` already writes.
fn parse(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok()?;
    serde_json::from_str(&pretty_json(text)).ok()
}

/// What the user changed: nodes opened or closed against their default (open above
/// depth 2), and how far each container's list was extended.
#[derive(Clone, Debug, Default)]
struct Expansion {
    toggled: HashSet<Path>,
    limits: HashMap<Path, usize>,
}

impl Expansion {
    fn is_open(&self, path: &Path, depth: usize) -> bool {
        (depth < 2) != self.toggled.contains(path)
    }

    fn limit(&self, path: &Path) -> usize {
        self.limits.get(path).copied().unwrap_or(PAGE)
    }

    /// Forgets the nodes that are not drawn, as React unmounts them.
    fn keep_only(&mut self, rows: &[Row]) {
        let drawn: HashSet<&Path> = rows
            .iter()
            .filter(|row| matches!(row.kind, RowKind::Container { .. }))
            .map(|row| &row.path)
            .collect();
        self.toggled.retain(|path| drawn.contains(path));
        self.limits.retain(|path, _| drawn.contains(path));
    }
}

fn flatten(root: &Value, expansion: &Expansion) -> Vec<Row> {
    let mut rows = Vec::new();
    push(root, None, Vec::new(), 0, expansion, &mut rows);
    rows
}

fn push(
    value: &Value,
    name: Option<String>,
    path: Path,
    depth: usize,
    expansion: &Expansion,
    rows: &mut Vec<Row>,
) {
    let Some(summary) = summary(value) else {
        let (text, string) = leaf_text(value);
        rows.push(Row {
            path,
            depth,
            name,
            kind: RowKind::Leaf { text, string },
        });
        return;
    };
    let open = expansion.is_open(&path, depth);
    rows.push(Row {
        path: path.clone(),
        depth,
        name,
        kind: RowKind::Container { open, summary },
    });
    if !open {
        return;
    }
    let limit = expansion.limit(&path);
    let total = match value {
        Value::Array(items) => items.len(),
        Value::Object(members) => members.len(),
        _ => 0,
    };
    let mut add = |key: String, child: &Value| {
        let mut child_path = path.clone();
        child_path.push(key.clone());
        push(child, Some(key), child_path, depth + 1, expansion, rows);
    };
    match value {
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate().take(limit) {
                add(i.to_string(), child);
            }
        }
        Value::Object(members) => {
            for (key, child) in members.iter().take(limit) {
                add(key.clone(), child);
            }
        }
        _ => {}
    }
    if total > limit {
        rows.push(Row {
            path,
            depth: depth + 1,
            name: None,
            kind: RowKind::More {
                shown: limit,
                total,
            },
        });
    }
}

/// The tree's state, kept in the model.
#[derive(Clone, Debug, Default)]
pub struct JsonTree {
    /// The text last given, to parse only when it changes.
    text: String,
    parsed: Option<Value>,
    expansion: Expansion,
    rows: Vec<Row>,
    /// The row the keys act on, and the first row drawn.
    pub selected: usize,
    pub offset: usize,
    height: usize,
    /// Where it was drawn, for the mouse.
    pub area: Rect,
}

impl JsonTree {
    /// The body to show. Nodes at the same paths keep what the user did with them.
    pub fn set_text(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        self.text = text.to_string();
        self.parsed = parse(text);
        self.rebuild();
        true
    }

    /// The tree is not shown: everything starts over when it is shown again.
    pub fn unmount(&mut self) {
        if self.text.is_empty() && self.rows.is_empty() {
            return;
        }
        *self = JsonTree::default();
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_valid(&self) -> bool {
        self.parsed.is_some()
    }

    fn rebuild(&mut self) {
        let keep = self.rows.get(self.selected).map(|row| row.path.clone());
        self.rows = self
            .parsed
            .as_ref()
            .map(|value| flatten(value, &self.expansion))
            .unwrap_or_default();
        self.expansion.keep_only(&self.rows);
        // The selection stays on its node where it is still drawn.
        if let Some(path) = keep {
            if let Some(at) = self
                .rows
                .iter()
                .position(|row| row.path == path && !matches!(row.kind, RowKind::More { .. }))
            {
                self.selected = at;
            }
        }
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
    }

    /// Opens or closes the container at `ix`.
    fn toggle(&mut self, ix: usize) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let path = row.path.clone();
        if !self.expansion.toggled.remove(&path) {
            self.expansion.toggled.insert(path);
        }
        self.selected = ix;
        self.rebuild();
    }

    /// `Show 100 more`: the list under `ix`'s container grows by a page.
    fn more(&mut self, ix: usize) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let path = row.path.clone();
        let limit = self.expansion.limit(&path) + PAGE;
        self.expansion.limits.insert(path, limit);
        self.rebuild();
        // The first of the new rows takes the selection.
        self.selected = ix.min(self.rows.len().saturating_sub(1));
    }

    /// Enter, Space or a click on a row: a container toggles, `Show more` shows more.
    fn press(&mut self, ix: usize) {
        match self.rows.get(ix).map(|row| &row.kind) {
            Some(RowKind::Container { .. }) => self.toggle(ix),
            Some(RowKind::More { .. }) => self.more(ix),
            _ => self.selected = ix,
        }
    }

    fn open_state(&self, ix: usize) -> Option<bool> {
        match self.rows.get(ix).map(|row| &row.kind) {
            Some(RowKind::Container { open, .. }) => Some(*open),
            _ => None,
        }
    }

    fn parent_of(&self, ix: usize) -> Option<usize> {
        let depth = self.rows.get(ix)?.depth;
        (0..ix).rev().find(|i| self.rows[*i].depth + 1 == depth)
    }

    fn select(&mut self, ix: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.selected = ix.clamp(0, last.max(0)) as usize;
        self.offset =
            crate::widgets::reveal::nearest(self.offset, self.height.max(1), self.selected);
    }

    /// True when the key was the tree's.
    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let at = self.selected as isize;
        let page = self.height.max(1) as isize;
        match key.code {
            KeyCode::Down | KeyCode::Char('j') if !ctrl => self.select(at + 1),
            KeyCode::Up | KeyCode::Char('k') if !ctrl => self.select(at - 1),
            KeyCode::PageDown => self.select(at + page),
            KeyCode::PageUp => self.select(at - page),
            KeyCode::Char('d') if ctrl => self.select(at + page / 2),
            KeyCode::Char('u') if ctrl => self.select(at - page / 2),
            KeyCode::Home | KeyCode::Char('g') if !ctrl => self.select(0),
            KeyCode::End | KeyCode::Char('G') if !ctrl => self.select(self.rows.len() as isize),
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.press(self.selected);
                self.select(self.selected as isize);
            }
            KeyCode::Right => match self.open_state(self.selected) {
                Some(false) => self.toggle(self.selected),
                Some(true) => self.select(at + 1),
                None => {}
            },
            KeyCode::Left => match self.open_state(self.selected) {
                Some(true) => self.toggle(self.selected),
                _ => {
                    if let Some(parent) = self.parent_of(self.selected) {
                        self.select(parent as isize);
                    }
                }
            },
            _ => return false,
        }
        true
    }

    /// A click on a row presses it; the wheel scrolls. True when it was over the tree.
    pub fn handle_mouse(&mut self, mouse: &MouseEvent) -> bool {
        let at = Position::new(mouse.column, mouse.row);
        if !self.area.contains(at) {
            return false;
        }
        let max = self.rows.len().saturating_sub(self.height);
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                self.offset = self.offset.saturating_add_signed(WHEEL).min(max);
            }
            MouseEventKind::ScrollUp => {
                self.offset = self.offset.saturating_add_signed(-WHEEL).min(max);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let ix = self.offset + (at.y - self.area.y) as usize;
                if ix < self.rows.len() {
                    self.press(ix);
                }
            }
            _ => {}
        }
        true
    }

    pub fn draw(&mut self, f: &mut Frame, area: Rect, theme: &Theme, focused: bool) {
        self.area = area;
        self.height = area.height as usize;
        if area.width == 0 || area.height == 0 {
            return;
        }
        if self.parsed.is_none() {
            super::empty_state::draw(f, area, "The body is not valid JSON.", theme);
            return;
        }
        let max = self.rows.len().saturating_sub(self.height);
        self.offset = self.offset.min(max);
        let room = area.width as usize;
        let lines: Vec<Line> = self
            .rows
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(self.height)
            .map(|(ix, row)| {
                let line = row_line(row, room, theme);
                if focused && ix == self.selected {
                    line.style(Style::new().bg(theme.hover))
                } else {
                    line
                }
            })
            .collect();
        f.render_widget(Paragraph::new(lines), area);
    }
}

/// One row: the indent, the chevron of a container, the key and the value, clipped to
/// `room` columns.
fn row_line(row: &Row, room: usize, theme: &Theme) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut left = room;
    let mut put = |spans: &mut Vec<Span<'static>>, text: String, style: Style| {
        if left == 0 {
            return;
        }
        let text = truncate(&text, left);
        left -= width(&text);
        spans.push(Span::styled(text, style));
    };
    put(&mut spans, " ".repeat(row.depth * INDENT), Style::new());
    let label = row.name.as_ref().map(|name| format!("{name}: "));
    match &row.kind {
        RowKind::Container { open, summary } => {
            let chevron = if *open { "▾ " } else { "▸ " };
            put(&mut spans, chevron.to_string(), theme.dim_text());
            if let Some(label) = label {
                put(&mut spans, label, theme.muted_text());
            }
            put(&mut spans, summary.clone(), theme.dim_text());
        }
        RowKind::Leaf { text, string } => {
            put(&mut spans, "  ".to_string(), Style::new());
            if let Some(label) = label {
                put(&mut spans, label, theme.muted_text());
            }
            let (value, style) = if *string {
                (format!("\"{}\"", one_line(text)), theme.text())
            } else {
                (text.clone(), Style::new().fg(theme.wire))
            };
            put(&mut spans, value, style);
        }
        RowKind::More { shown, total } => {
            let rest = total - shown;
            put(&mut spans, "  ".to_string(), Style::new());
            put(
                &mut spans,
                format!("Show {} more of {rest}", PAGE.min(rest)),
                Style::new().fg(theme.wire),
            );
        }
    }
    Line::from(spans)
}

/// A string's line breaks and tabs as the escapes JSON writes, so a value stays on its
/// row.
fn one_line(text: &str) -> String {
    text.replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test::{press, render, theme};

    fn shape(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|row| {
                let name = row.name.clone().unwrap_or_default();
                let what = match &row.kind {
                    RowKind::Container { open, summary } => {
                        format!("{} {summary}", if *open { "v" } else { ">" })
                    }
                    RowKind::Leaf { text, .. } => text.clone(),
                    RowKind::More { shown, total } => format!("more {shown}/{total}"),
                };
                format!("{}{name}={what}", "  ".repeat(row.depth))
            })
            .collect()
    }

    fn tree(text: &str) -> JsonTree {
        let mut tree = JsonTree::default();
        let _ = tree.set_text(text);
        tree
    }

    #[test]
    fn nodes_above_depth_two_start_open_and_index_keys_come_first() {
        let t = tree(r#"{"a":{"b":{"c":1}},"s":"x","n":null}"#);
        assert_eq!(
            shape(t.rows()),
            ["=v {3}", "  a=v {1}", "    b=> {1}", "  s=x", "  n=null"]
        );
        let t = tree(r#"{"b":1,"2":2,"a":3,"1":4}"#);
        assert_eq!(
            shape(t.rows()),
            ["=v {4}", "  1=4", "  2=2", "  b=1", "  a=3"]
        );
        assert!(!tree("{nope").is_valid());
    }

    #[test]
    fn enter_space_left_and_right_fold_and_unfold() {
        let mut t = tree(r#"{"a":{"b":{"c":true}},"z":1}"#);
        t.height = 10;
        // Down to `b`, closed below depth two: Right opens it, Left closes it again.
        assert!(t.handle_key(&key(KeyCode::Char('j'))));
        assert!(t.handle_key(&key(KeyCode::Down)));
        assert_eq!(t.selected, 2);
        t.handle_key(&key(KeyCode::Right));
        assert_eq!(
            shape(t.rows()),
            [
                "=v {2}",
                "  a=v {1}",
                "    b=v {1}",
                "      c=true",
                "  z=1"
            ]
        );
        // Right on an open node goes to its first child; Left from a leaf to its parent.
        t.handle_key(&key(KeyCode::Right));
        assert_eq!(t.selected, 3);
        t.handle_key(&key(KeyCode::Left));
        assert_eq!(t.selected, 2);
        t.handle_key(&key(KeyCode::Left));
        assert_eq!(shape(t.rows())[2], "    b=> {1}");
        // Enter and Space toggle; closing `a` forgets that `b` was opened.
        t.handle_key(&key(KeyCode::Right));
        t.handle_key(&key(KeyCode::Char('k')));
        assert_eq!(t.selected, 1);
        t.handle_key(&key(KeyCode::Enter));
        assert_eq!(shape(t.rows()), ["=v {2}", "  a=> {1}", "  z=1"]);
        t.handle_key(&key(KeyCode::Char(' ')));
        assert_eq!(
            shape(t.rows()),
            ["=v {2}", "  a=v {1}", "    b=> {1}", "  z=1"]
        );
        // G and g.
        t.handle_key(&key(KeyCode::Char('G')));
        assert_eq!(t.selected, 3);
        t.handle_key(&key(KeyCode::Char('g')));
        assert_eq!(t.selected, 0);
    }

    #[test]
    fn long_arrays_come_in_pages() {
        let items: Vec<u32> = (0..250).collect();
        let mut t = tree(&serde_json::to_string(&items).unwrap());
        assert_eq!(t.rows().len(), 1 + PAGE + 1);
        t.height = 20;
        t.handle_key(&key(KeyCode::End));
        assert_eq!(
            t.rows().last().unwrap().kind,
            RowKind::More {
                shown: 100,
                total: 250
            }
        );
        t.handle_key(&key(KeyCode::Enter));
        assert_eq!(t.rows().len(), 1 + 200 + 1);
        t.handle_key(&key(KeyCode::End));
        t.handle_key(&key(KeyCode::Enter));
        assert_eq!(t.rows().len(), 1 + 250);
    }

    #[test]
    fn the_rows_draw_with_their_chevrons_clipped() {
        let mut t =
            tree(r#"{"name":"a very long value that will not fit","list":[1,2],"deep":{"x":{}}}"#);
        let th = theme();
        let out = render(30, 6, |f| t.draw(f, Rect::new(0, 0, 30, 6), &th, true));
        insta::assert_snapshot!(out);
    }

    fn key(code: KeyCode) -> KeyEvent {
        match press(code) {
            crossterm::event::Event::Key(key) => key,
            _ => unreachable!(),
        }
    }
}
