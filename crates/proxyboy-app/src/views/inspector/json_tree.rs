//! `src/components/JsonTree.tsx`: a JSON body as a tree that opens and closes.
//!
//! The nodes are flattened into the rows that are open (ARCHITECTURE.md §9) and drawn in
//! a virtual list, so a ten-thousand-item answer is cheap. A long string wraps as in the
//! web UI, so rows differ in height: the list is gpui's `list`, which measures them,
//! rather than `uniform_list`.
//!
//! What the user opened, closed or extended is kept by a node's path, as React keeps a
//! `Node`'s state by its place among the keys: it carries over to another flow's body
//! where that body has a node at the same path, and it is forgotten for a node that is
//! no longer drawn (its parent closed, the body without it) and when the tree is not
//! shown at all (`unmount`).

use std::collections::{HashMap, HashSet};

use gpui::{
    div, list, prelude::*, px, Context, HighlightStyle, ListAlignment, ListState, Role,
    SharedString, Window,
};
use gpui_base::SelectableText;
use gpui_component::scroll::Scrollbar;
use serde_json::Value;

use crate::assets;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::empty_state::empty_state;
use crate::widgets::reveal::stop;
use crate::widgets::{focus_ring, icon};
use proxyboy_logic::format::pretty_json;
use proxyboy_logic::json_diff::scalar_json;

/// Large arrays render in pages so a 10k-item response does not freeze the view.
const PAGE: usize = 100;
/// `paddingLeft: depth * 14`.
const INDENT: f32 = 14.;

/// A node's place in the document: the keys and indices from the root.
type Path = Vec<String>;

#[derive(Clone, Debug, PartialEq)]
enum RowKind {
    /// An object or array: `{3}` or `[3]`.
    Container { open: bool, summary: String },
    /// A string, number, boolean or null, as the TSX's `Leaf` shows it.
    Leaf { text: String, string: bool },
    /// `Show 100 more of 250` under a container cut at its limit.
    More { shown: usize, total: usize },
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    path: Path,
    depth: usize,
    /// None for the root.
    name: Option<String>,
    kind: RowKind,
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
        // `String(value)`: numbers as JavaScript writes them.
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
#[derive(Default)]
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
    let entries: Vec<(String, &Value)> = match value {
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        Value::Object(members) => members.iter().map(|(k, v)| (k.clone(), v)).collect(),
        _ => Vec::new(),
    };
    let total = entries.len();
    for (key, child) in entries.into_iter().take(limit) {
        let mut child_path = path.clone();
        child_path.push(key.clone());
        push(child, Some(key), child_path, depth + 1, expansion, rows);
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

/// The rows that changed between `old` and `new`: the same rows before and after are
/// left to the list, which keeps its scroll position (React's does).
fn changed(old: &[Row], new: &[Row]) -> (std::ops::Range<usize>, usize) {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (head..old.len() - tail, new.len() - head - tail)
}

pub struct JsonTree {
    /// The text last given, to parse only when it changes.
    text: String,
    parsed: Option<Value>,
    expansion: Expansion,
    rows: Vec<Row>,
    list: ListState,
    /// As tall as its rows, in a plain column, instead of a virtual list filling its
    /// parent: for a place whose column scrolls as a whole (the Trace detail).
    fit_content: bool,
}

impl JsonTree {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            parsed: None,
            expansion: Expansion::default(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            fit_content: false,
        }
    }

    /// A tree as tall as its open rows, as JsonTree.tsx is: the rows are laid out in a
    /// plain column, which grows and shrinks with them and wraps a long value over as
    /// many lines as it needs. Nodes start closed below depth two and arrays come in
    /// pages, so the rows stay few unless the user opens them.
    pub fn fit_content() -> Self {
        Self {
            fit_content: true,
            ..Self::new()
        }
    }

    /// The body to show. Nodes at the same paths keep what the user did with them.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.text == text {
            return;
        }
        self.text = text.to_string();
        self.parsed = parse(text);
        self.rebuild();
        cx.notify();
    }

    /// The tree is not shown: everything starts over when it is shown again.
    pub fn unmount(&mut self, cx: &mut Context<Self>) {
        if self.text.is_empty() && self.rows.is_empty() && self.expansion.toggled.is_empty() {
            return;
        }
        self.text.clear();
        self.parsed = None;
        self.expansion = Expansion::default();
        self.rows.clear();
        self.list.reset(0);
        cx.notify();
    }

    fn rebuild(&mut self) {
        let rows = self
            .parsed
            .as_ref()
            .map(|value| flatten(value, &self.expansion))
            .unwrap_or_default();
        self.expansion.keep_only(&rows);
        let (old, count) = changed(&self.rows, &rows);
        self.list.splice(old, count);
        self.rows = rows;
    }

    fn toggle(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let path = row.path.clone();
        if !self.expansion.toggled.remove(&path) {
            self.expansion.toggled.insert(path);
        }
        self.rebuild();
        cx.notify();
    }

    fn more(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(ix) else {
            return;
        };
        let path = row.path.clone();
        let limit = self.expansion.limit(&path) + PAGE;
        self.expansion.limits.insert(path, limit);
        self.rebuild();
        cx.notify();
    }

    fn render_row(&self, ix: usize, t: &Tokens, cx: &mut Context<Self>) -> gpui::AnyElement {
        let row = &self.rows[ix];
        let pad = row.depth as f32 * INDENT;
        let label = row.name.as_ref().map(|name| format!("{name}: "));
        match &row.kind {
            // A `<button>`: in the tab order, `hover:bg-hover focus-visible:bg-hover`.
            RowKind::Container { open, summary } => stop(
                div()
                    .id(("json-node", ix))
                    .role(Role::Button)
                    .aria_expanded(*open)
                    .flex()
                    .w_full()
                    .items_center()
                    .cursor_pointer()
                    .pl(px(pad))
                    .hover(|s| s.bg(t.hover))
                    .focus_visible(|s| s.bg(t.hover))
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                        window.prevent_default()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(ix, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .w(px(16.))
                            .justify_center()
                            .child(icon(
                                if *open {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                px(12.),
                                t.faint,
                            )),
                    )
                    .children(label.map(|label| div().text_color(t.muted).child(label)))
                    .child(
                        div()
                            .text_color(t.faint)
                            .child(SharedString::from(summary.clone())),
                    ),
            )
            .into_any_element(),
            RowKind::Leaf { text, string } => {
                // The key and the value are one run of text, so a wrapped value goes on
                // under the key.
                let label = label.unwrap_or_default();
                let value = if *string {
                    format!("\"{text}\"")
                } else {
                    text.clone()
                };
                let all = format!("{label}{value}");
                let style = |color| HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                };
                let mut runs = Vec::new();
                if !label.is_empty() {
                    runs.push((0..label.len(), style(t.muted)));
                }
                runs.push((
                    label.len()..all.len(),
                    style(if *string { t.fg } else { t.wire }),
                ));
                div()
                    .w_full()
                    .pl(px(pad + 16.))
                    .child(
                        SelectableText::new(("json-leaf", ix), SharedString::from(all))
                            .highlights(runs)
                            .selection_color(t.wire_bg),
                    )
                    .into_any_element()
            }
            RowKind::More { shown, total } => {
                let rest = total - shown;
                div()
                    .flex()
                    .pl(px(pad + 16.))
                    .child(stop(
                        div()
                            .id(("json-more", ix))
                            .role(Role::Button)
                            .cursor_pointer()
                            .text_color(t.wire)
                            .hover(|s| s.underline())
                            .focus_visible(|s| s.shadow(focus_ring(t)))
                            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| this.more(ix, cx)))
                            .child(SharedString::from(format!(
                                "Show {} more of {rest}",
                                PAGE.min(rest)
                            ))),
                    ))
                    .into_any_element()
            }
        }
    }
}

impl Render for JsonTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        if self.parsed.is_none() {
            return empty_state(&t, "The body is not valid JSON.").into_any_element();
        }
        if self.fit_content {
            // `p-2 font-mono text-[12px] leading-[22px]`
            return div()
                .w_full()
                .p(px(8.))
                .font_family(assets::MONO)
                .text_size(px(12.))
                .line_height(px(22.))
                .children((0..self.rows.len()).map(|ix| self.render_row(ix, &t, cx)))
                .into_any_element();
        }
        let this = cx.entity().downgrade();
        let rows = list(self.list.clone(), move |ix, _, cx| {
            let t = cx.tokens().clone();
            this.update(cx, |this, cx| this.render_row(ix, &t, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .size_full();
        // `h-full overflow-auto p-2 font-mono text-[12px] leading-[22px]`
        div()
            .relative()
            .size_full()
            .p(px(8.))
            .font_family(assets::MONO)
            .text_size(px(12.))
            .line_height(px(22.))
            .child(rows)
            .child(Scrollbar::vertical(&self.list))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn nodes_above_depth_two_start_open() {
        let value = parse(r#"{"a":{"b":{"c":1}},"s":"x","n":null}"#).unwrap();
        assert_eq!(
            shape(&flatten(&value, &Expansion::default())),
            ["=v {3}", "  a=v {1}", "    b=> {1}", "  s=x", "  n=null"]
        );
    }

    #[test]
    fn index_keys_come_first_as_javascript_lists_them() {
        let value = parse(r#"{"b":1,"2":2,"a":3,"1":4}"#).unwrap();
        assert_eq!(
            shape(&flatten(&value, &Expansion::default())),
            ["=v {4}", "  1=4", "  2=2", "  b=1", "  a=3"]
        );
        assert!(parse("{nope").is_none());
    }

    #[test]
    fn opening_and_closing_flips_the_default() {
        let value = parse(r#"{"a":{"b":{"c":true}}}"#).unwrap();
        let mut expansion = Expansion::default();
        expansion
            .toggled
            .insert(vec!["a".to_string(), "b".to_string()]);
        assert_eq!(
            shape(&flatten(&value, &expansion)),
            ["=v {1}", "  a=v {1}", "    b=v {1}", "      c=true"]
        );
        expansion.toggled.insert(Vec::new());
        assert_eq!(shape(&flatten(&value, &expansion)), ["=> {1}"]);
    }

    #[test]
    fn closing_a_node_forgets_what_was_opened_inside_it() {
        let value = parse(r#"{"a":{"b":{"c":true}}}"#).unwrap();
        let mut expansion = Expansion::default();
        let inner = vec!["a".to_string(), "b".to_string()];
        expansion.toggled.insert(inner.clone());
        expansion.toggled.insert(vec!["a".to_string()]);
        let rows = flatten(&value, &expansion);
        expansion.keep_only(&rows);
        assert!(!expansion.toggled.contains(&inner));
        expansion.toggled.remove(&vec!["a".to_string()]);
        assert_eq!(
            shape(&flatten(&value, &expansion)),
            ["=v {1}", "  a=v {1}", "    b=> {1}"]
        );
    }

    #[test]
    fn long_arrays_come_in_pages() {
        let items: Vec<u32> = (0..250).collect();
        let value = serde_json::to_value(items).unwrap();
        let mut expansion = Expansion::default();
        let rows = flatten(&value, &expansion);
        assert_eq!(rows.len(), 1 + PAGE + 1);
        assert_eq!(
            rows.last().unwrap().kind,
            RowKind::More {
                shown: 100,
                total: 250
            }
        );
        expansion.limits.insert(Vec::new(), 200);
        let rows = flatten(&value, &expansion);
        assert_eq!(rows.len(), 1 + 200 + 1);
        expansion.limits.insert(Vec::new(), 300);
        assert_eq!(flatten(&value, &expansion).len(), 1 + 250);
    }

    #[test]
    fn only_the_rows_that_changed_are_replaced() {
        let value = parse(r#"{"a":{"x":1,"y":2},"b":3}"#).unwrap();
        let before = flatten(&value, &Expansion::default());
        let mut expansion = Expansion::default();
        expansion.toggled.insert(vec!["a".to_string()]);
        let after = flatten(&value, &expansion);
        // Row 1 (`a`) closes and its two children go; the root and `b` stay.
        assert_eq!(changed(&before, &after), (1..4, 1));
        let (same, count) = changed(&after, &after);
        assert!(same.is_empty() && count == 0);
    }
}
