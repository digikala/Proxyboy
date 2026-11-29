//! The rows of a comparison, side by side. Port of `src/features/diff/DiffList.tsx`.
//!
//! The rows are one height (`uniform_list`): a long value is cut with an ellipsis instead
//! of wrapping, and the row's tooltip holds its whole line on each side with its path.
//! The column captions (`header` in the TSX) are drawn by the screen above the list.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, relative, uniform_list, Context, EventEmitter, FontWeight, HighlightStyle,
    Hsla, Pixels, Role, ScrollStrategy, SharedString, StrikethroughStyle, StyledText,
    UniformListScrollHandle, Window,
};
use gpui_component::scroll::ScrollableElement as _;

use crate::assets;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::diff_parts::{build_items, Item};
use proxyboy_logic::json_diff::{
    changed_span, line_text as line_text_of, scalar_json, DiffRow, JsonDiff, Line, LineToken,
    RowKind,
};

/// A row's height (`min-h-[25px]`; a long value does not wrap here).
pub const ROW_HEIGHT: Pixels = px(25.);
/// The column captions above the rows (`h-8`).
pub const HEADER_HEIGHT: Pixels = px(32.);
/// The line-number column and the glyph column (`grid-cols-[34px_minmax(0,1fr)_30px_minmax(0,1fr)]`).
pub const NUMBER_WIDTH: Pixels = px(34.);
pub const GLYPH_WIDTH: Pixels = px(30.);
/// `1ch` of IBM Plex Mono at 12px: every glyph is 600 units of a 1000-unit em.
const CH: f32 = 7.2;

/// Where a row sits in the outlined current difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ring {
    None,
    Top,
    Middle,
    Bottom,
    Whole,
}

pub enum DiffListEvent {
    /// A row of this difference was clicked.
    Pick(usize),
}

pub struct DiffList {
    diff: Rc<JsonDiff>,
    show_unchanged: bool,
    current: Option<usize>,
    /// Unfolded runs, by the row they start at.
    expanded: HashSet<usize>,
    items: Vec<Item>,
    item_of_row: HashMap<usize, usize>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<DiffListEvent> for DiffList {}

impl DiffList {
    pub fn new(diff: Rc<JsonDiff>, show_unchanged: bool, current: Option<usize>) -> Self {
        let mut list = Self {
            diff,
            show_unchanged,
            current,
            expanded: HashSet::new(),
            items: Vec::new(),
            item_of_row: HashMap::new(),
            scroll: UniformListScrollHandle::new(),
        };
        list.rebuild();
        list
    }

    fn rebuild(&mut self) {
        self.items = build_items(&self.diff.rows, &self.expanded, self.show_unchanged);
        self.item_of_row = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                Item::Row { row } => Some((*row, index)),
                Item::Fold { .. } => None,
            })
            .collect();
    }

    /// What the screen holds: the comparison, the fold option and the current difference.
    pub fn set(
        &mut self,
        diff: &Rc<JsonDiff>,
        show_unchanged: bool,
        current: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let new_diff = !Rc::ptr_eq(diff, &self.diff);
        if new_diff || show_unchanged != self.show_unchanged {
            // Folds are identified by row position, which means nothing in a new comparison.
            if new_diff {
                self.expanded.clear();
                self.diff = diff.clone();
            }
            self.show_unchanged = show_unchanged;
            self.rebuild();
            cx.notify();
        }
        if current != self.current {
            self.current = current;
            cx.notify();
        }
    }

    /// How many lines the list shows, folds included.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Brings a difference to the middle of the list.
    pub fn scroll_to(&self, difference: usize) {
        let row = self.diff.differences.get(difference).map(|d| d.row);
        if let Some(index) = row.and_then(|row| self.item_of_row.get(&row)) {
            self.scroll.scroll_to_item(*index, ScrollStrategy::Center);
        }
    }

    /// The difference shown at a list index; None for unchanged rows, folds and the ends.
    fn diff_at(&self, index: Option<usize>) -> Option<Option<usize>> {
        match self.items.get(index?)? {
            Item::Row { row } => Some(self.diff.rows[*row].diff),
            Item::Fold { .. } => None,
        }
    }

    fn ring_of(&self, index: usize) -> Ring {
        let Some(current) = self.current else {
            return Ring::None;
        };
        let is_current = |at: Option<usize>| self.diff_at(at) == Some(Some(current));
        if !is_current(Some(index)) {
            return Ring::None;
        }
        let first = !is_current(index.checked_sub(1));
        let last = !is_current(Some(index + 1));
        match (first, last) {
            (true, true) => Ring::Whole,
            (true, false) => Ring::Top,
            (false, true) => Ring::Bottom,
            (false, false) => Ring::Middle,
        }
    }

    fn render_items(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let t = cx.tokens().clone();
        range
            .filter_map(|index| {
                let item = *self.items.get(index)?;
                Some(match item {
                    Item::Row { row } => {
                        let ring = self.ring_of(index);
                        row_view(&self.diff.rows[row], row, ring, &t, cx).into_any_element()
                    }
                    Item::Fold { from, to } => div()
                        .id(("fold", from))
                        .h(ROW_HEIGHT)
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t.stripe)
                        .font_family(assets::SANS)
                        .text_size(px(12.))
                        .text_color(t.faint)
                        .cursor_pointer()
                        .hover(|s| s.text_color(t.wire))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.expanded.insert(from);
                            this.rebuild();
                            cx.notify();
                        }))
                        .child(format!("⋯ Show {} unchanged lines", to - from))
                        .into_any_element(),
                })
            })
            .collect()
    }
}

/// A row: its number, the left line, the glyph of its kind, the right line.
fn row_view(
    row: &DiffRow,
    index: usize,
    ring: Ring,
    t: &Tokens,
    cx: &mut Context<DiffList>,
) -> impl IntoElement {
    // A scalar that changed: mark the characters that differ.
    let mut span = None;
    if row.kind == RowKind::Changed {
        if let (Some(left), Some(right)) = (&row.left, &row.right) {
            if let (LineToken::Scalar(a), LineToken::Scalar(b)) = (&left.token, &right.token) {
                if left.key == right.key {
                    let found = changed_span(&scalar_json(a), &scalar_json(b));
                    if found.0 + found.1 > 0 {
                        span = Some(found);
                    }
                }
            }
        }
    }
    let (glyph, glyph_color) = match row.kind {
        RowKind::Same => ("", t.fg),
        RowKind::Added => ("+", t.fg),
        RowKind::Removed => ("−", t.err),
        RowKind::Changed => ("~", t.wire),
    };
    let pick = row.diff;
    div()
        .id(("row", index))
        .flex()
        .h(ROW_HEIGHT)
        .w_full()
        .relative()
        .line_height(px(17.))
        .role(Role::Row)
        // `aria-current`: the rows of the current difference.
        .aria_selected(ring != Ring::None)
        .tooltip(tooltip(row_title(row)))
        .when_some(pick, |this, difference| {
            this.cursor_pointer()
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(DiffListEvent::Pick(difference))))
        })
        .child(
            div()
                .w(NUMBER_WIDTH)
                .flex_none()
                .py(px(4.))
                .pr(px(10.))
                .text_right()
                .text_color(t.faint)
                .child((index + 1).to_string()),
        )
        .child(half(row, Side::Left, span, t))
        .child(
            div()
                .id(("glyph", index))
                .w(GLYPH_WIDTH)
                .flex_none()
                .py(px(4.))
                .text_center()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(glyph_color)
                .when(row.kind != RowKind::Same, |this| {
                    this.role(Role::Label).aria_label(kind_name(row.kind))
                })
                .child(glyph),
        )
        .child(half(row, Side::Right, span, t))
        // The outline of the current difference: one box around all of its rows, laid
        // over them so that no column moves (the inset shadows of the TSX).
        .when(ring != Ring::None, |this| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_l_1()
                    .border_r_1()
                    .border_color(t.wire)
                    .when(matches!(ring, Ring::Top | Ring::Whole), |this| {
                        this.border_t_1()
                    })
                    .when(matches!(ring, Ring::Bottom | Ring::Whole), |this| {
                        this.border_b_1()
                    }),
            )
        })
}

fn kind_name(kind: RowKind) -> &'static str {
    match kind {
        RowKind::Same => "",
        RowKind::Added => "added",
        RowKind::Removed => "removed",
        RowKind::Changed => "changed",
    }
}

/// The row's tooltip: its whole line on each side (a long value is cut in the row),
/// then its path.
fn row_title(row: &DiffRow) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in [&row.left, &row.right].into_iter().flatten() {
        let text = line_text_of(line).trim_start().to_string();
        if !lines.contains(&text) {
            lines.push(text);
        }
    }
    lines.push(row.path.clone());
    lines.join("\n")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// One half of a row; the colours follow from the row's kind.
fn half(row: &DiffRow, side: Side, span: Option<(usize, usize)>, t: &Tokens) -> impl IntoElement {
    let line = if side == Side::Left {
        row.left.as_ref()
    } else {
        row.right.as_ref()
    };
    let base = div().flex_1().min_w_0().h_full().overflow_hidden();
    let Some(line) = line else {
        return base.bg(t.bg);
    };
    let base = match row.kind {
        RowKind::Removed => base.bg(t.err_bg).text_color(t.err),
        RowKind::Added => base
            .bg(alpha(t.fg, 0.12))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.fg),
        RowKind::Changed => base
            .bg(t.wire_bg)
            .text_color(t.fg)
            .when(side == Side::Right, |this| {
                this.font_weight(FontWeight::SEMIBOLD)
            }),
        RowKind::Same => base.text_color(t.muted),
    };
    base.child(line_text(line, span, row.kind == RowKind::Removed, t))
}

fn alpha(color: Hsla, a: f32) -> Hsla {
    Hsla {
        a: color.a * a,
        ..color
    }
}

/// A line as JSON text; padding rather than spaces for the indent.
fn line_text(
    line: &Line,
    span: Option<(usize, usize)>,
    struck: bool,
    t: &Tokens,
) -> impl IntoElement {
    let mut text = String::new();
    if let Some(key) = &line.key {
        text.push_str(&serde_json::to_string(key).unwrap_or_default());
        text.push_str(": ");
    }
    let value_at = text.len();
    let value = match &line.token {
        LineToken::Scalar(value) => scalar_json(value),
        other => other.bracket().unwrap_or_default().to_string(),
    };
    text.push_str(&value);
    if line.comma {
        text.push(',');
    }
    let mut highlights = Vec::new();
    if struck {
        highlights.push((
            0..text.len(),
            HighlightStyle {
                strikethrough: Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(t.err),
                }),
                ..Default::default()
            },
        ));
    }
    if let (Some((start, end)), LineToken::Scalar(_)) = (span, &line.token) {
        let range = value_at + start..value_at + value.len() - end;
        if !range.is_empty() {
            // `rounded-sm bg-wire/25`
            highlights.push((
                range,
                HighlightStyle {
                    background_color: Some(alpha(t.wire, 0.25)),
                    ..Default::default()
                },
            ));
        }
    }
    let styled: SharedString = text.into();
    div()
        .py(px(4.))
        .pr(px(10.))
        .pl(px(10. + line.indent as f32 * 2. * CH))
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(StyledText::new(styled).with_highlights(highlights))
}

impl Render for DiffList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.items.len();
        div()
            .relative()
            .size_full()
            .font_family(assets::MONO)
            .text_size(px(12.))
            .line_height(relative(1.4))
            .child(
                uniform_list("diff-rows", count, cx.processor(Self::render_items))
                    .track_scroll(&self.scroll)
                    .size_full(),
            )
            .vertical_scrollbar(&self.scroll)
    }
}
