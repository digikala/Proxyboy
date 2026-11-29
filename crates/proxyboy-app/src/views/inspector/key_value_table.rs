//! `src/components/KeyValueTable.tsx`: names and values in two columns (headers, query,
//! form fields, cookies, the summary). With a find text only the rows that contain it
//! are shown, its matches marked.
//!
//! Each cell is selectable text on its own (`selectable` on the body); a selection does
//! not run across cells.

use std::ops::Range;

use gpui::{
    div, prelude::*, px, AnyElement, ElementId, HighlightStyle, Hsla, SharedString,
    TextStyleRefinement,
};
use gpui_base::SelectableText;
use gpui_component::scroll::ScrollableElement as _;
use proxyboy_core::flow::Header;

use crate::assets;
use crate::theme::Tokens;
use crate::widgets::caption::caption;
use crate::widgets::empty_state::empty_state;

/// Start offsets of the case-insensitive occurrences of `needle` (already lower-case)
/// in `text`, none overlapping. Lower-casing can change the length of a few characters;
/// such a text has no offsets to mark (`highlight` of the TSX), though it still counts.
fn occurrences(text: &str, needle: &str) -> (usize, Option<Vec<usize>>) {
    if needle.is_empty() {
        return (0, Some(Vec::new()));
    }
    let haystack = text.to_lowercase();
    let mut starts = Vec::new();
    let mut from = 0;
    while let Some(at) = haystack[from..].find(needle) {
        starts.push(from + at);
        from += at + needle.len();
    }
    let count = starts.len();
    (count, (haystack.len() == text.len()).then_some(starts))
}

/// The rows a find text leaves and the number of its matches (`useMemo` of the TSX);
/// every row and no count without one.
pub fn visible<'a>(rows: &'a [Header], find: &str) -> (Vec<&'a Header>, usize) {
    let needle = find.trim().to_lowercase();
    if needle.is_empty() {
        return (rows.iter().collect(), 0);
    }
    let mut total = 0;
    let kept = rows
        .iter()
        .filter(|row| {
            let hits = occurrences(&row.name, &needle).0 + occurrences(&row.value, &needle).0;
            total += hits;
            hits > 0
        })
        .collect();
    (kept, total)
}

/// `<mark className="rounded-xs bg-mark text-on-mark">` over every match.
/// A text highlight has no corners, so the marks are square (`rounded-xs` is lost).
fn marks(text: &str, needle: &str, t: &Tokens) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some(starts) = occurrences(text, needle).1 else {
        return Vec::new();
    };
    starts
        .into_iter()
        .map(|at| {
            (
                at..at + needle.len(),
                HighlightStyle {
                    background_color: Some(t.mark),
                    color: Some(t.on_mark),
                    ..Default::default()
                },
            )
        })
        .collect()
}

fn cell_text(id: ElementId, text: &str, needle: &str, color: Hsla, t: &Tokens) -> impl IntoElement {
    SelectableText::new(id, SharedString::from(text.to_string()))
        .text_style(TextStyleRefinement {
            color: Some(color),
            ..Default::default()
        })
        .selection_color(t.wire_bg)
        .highlights(marks(text, needle, t))
}

/// The table, or its empty state. `id` keeps the cells' selections apart from other
/// tables'.
pub fn key_value_table(
    id: &'static str,
    rows: &[Header],
    empty: &str,
    find: &str,
    t: &Tokens,
) -> AnyElement {
    if rows.is_empty() {
        return empty_state(t, empty.to_string()).into_any_element();
    }
    let needle = find.trim().to_lowercase();
    let (shown, _) = visible(rows, find);
    if shown.is_empty() {
        return empty_state(t, format!("No row contains “{}”", find.trim())).into_any_element();
    }
    // `w-[34%] py-1.5 pr-2 pl-4` and `py-1.5 pr-4 pl-2`.
    let key_cell = |row: gpui::Div| {
        row.w(gpui::relative(0.34))
            .flex_none()
            .py(px(6.))
            .pr(px(8.))
            .pl(px(16.))
    };
    let value_cell = |row: gpui::Div| row.flex_1().min_w_0().py(px(6.)).pr(px(16.)).pl(px(8.));
    // `sticky top-0 bg-panel text-[10px] tracking-[0.08em] text-faint uppercase`, with
    // `border-b border-line` under each heading.
    let head = div()
        .flex()
        .flex_none()
        .bg(t.panel)
        .border_b_1()
        .border_color(t.line)
        .child(key_cell(div()).child(caption("Key")))
        .child(value_cell(div()).child(caption("Value")));
    // The line under a row is `border-line/60`.
    let row_line = Hsla {
        a: t.line.a * 0.6,
        ..t.line
    };
    let body = div()
        .id(SharedString::from(format!("{id}-rows")))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .children(shown.into_iter().enumerate().map(|(i, row)| {
            div()
                .flex()
                .items_start()
                .border_b_1()
                .border_color(row_line)
                .child(key_cell(div()).child(cell_text(
                    ElementId::from((SharedString::from(format!("{id}-key")), i)),
                    &row.name,
                    &needle,
                    t.muted,
                    t,
                )))
                .child(value_cell(div()).child(cell_text(
                    ElementId::from((SharedString::from(format!("{id}-value")), i)),
                    &row.value,
                    &needle,
                    t.fg,
                    t,
                )))
        }))
        .overflow_y_scrollbar();
    // `w-full table-fixed font-mono text-[12px]`
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .font_family(assets::MONO)
        .text_size(px(12.))
        .child(head)
        .child(body)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, value: &str) -> Header {
        Header {
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn a_find_text_keeps_the_rows_that_hold_it_and_counts_every_match() {
        let rows = [
            row("Content-Type", "application/json"),
            row("Accept", "*/*"),
            row("X-Json", "json and JSON"),
        ];
        let (shown, count) = visible(&rows, " json ");
        assert_eq!(shown.len(), 2);
        assert_eq!(count, 4);
        let (shown, count) = visible(&rows, "");
        assert_eq!((shown.len(), count), (3, 0));
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(occurrences("aaaa", "aa"), (2, Some(vec![0, 2])));
        assert_eq!(occurrences("AbcABC", "abc"), (2, Some(vec![0, 3])));
    }

    #[test]
    fn a_text_that_changes_length_when_lowered_is_counted_but_not_marked() {
        // "İ" lower-cases to two characters.
        let (count, starts) = occurrences("İx x", "x");
        assert_eq!(count, 2);
        assert!(starts.is_none());
    }
}
