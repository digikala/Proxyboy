//! `crates/proxyboy-app/src/views/inspector/key_value_table.rs` (`KeyValueTable.tsx`):
//! names and values in two columns (headers, query, form fields, cookies, the summary).
//! With a find text only the rows that contain it are shown, its matches marked.
//!
//! The key column is 34% of the width, as the app's. A value's own line breaks (the
//! Summary's rules, a JWT's claims) give it more rows; a line longer than its column is
//! clipped with `…` (D7). Only the rows in view are drawn; Up, Down, the page keys and
//! `j k g G ^d ^u` scroll.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::flow::Header;

use crate::theme::Theme;
use crate::widgets::caption::caption;
use crate::widgets::{empty_state, fit};

/// Start offsets of the case-insensitive occurrences of `needle` (already lower-case)
/// in `text`, none overlapping. Lower-casing can change the length of a few characters;
/// such a text has no offsets to mark, though it still counts.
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

/// The rows a find text leaves and the number of its matches; every row and no count
/// without one.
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

/// One cell's line, clipped to `room` columns, with the matches of `needle` marked.
fn cell(text: &str, needle: &str, room: usize, style: Style, theme: &Theme) -> Vec<Span<'static>> {
    let shown = fit(text, room);
    let mark = Style::new().fg(theme.on_mark).bg(theme.mark);
    let Some(starts) = occurrences(&shown, needle).1.filter(|s| !s.is_empty()) else {
        return vec![Span::styled(shown, style)];
    };
    let mut spans = Vec::new();
    let mut at = 0;
    for start in starts {
        if start > at {
            spans.push(Span::styled(shown[at..start].to_string(), style));
        }
        let end = start + needle.len();
        spans.push(Span::styled(shown[start..end].to_string(), mark));
        at = end;
    }
    if at < shown.len() {
        spans.push(Span::styled(shown[at..].to_string(), style));
    }
    spans
}

/// The display rows of the table: a row per line of each value, the key on the first.
fn lines_of<'a>(rows: &[&'a Header]) -> Vec<(&'a str, &'a str, bool)> {
    let mut out = Vec::new();
    for row in rows {
        for (i, line) in row.value.split('\n').enumerate() {
            out.push((if i == 0 { row.name.as_str() } else { "" }, line, i == 0));
        }
    }
    out
}

/// The table, or its empty state. `offset` is its scroll, `height` the rows its body had.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    f: &mut Frame,
    area: Rect,
    rows: &[Header],
    empty: &str,
    find: &str,
    offset: &mut usize,
    height: &mut usize,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    if rows.is_empty() {
        empty_state::draw(f, area, empty, theme);
        return;
    }
    let needle = find.trim().to_lowercase();
    let (shown, _) = visible(rows, find);
    if shown.is_empty() {
        // The app's curly quotes are outside D7.
        empty_state::draw(
            f,
            area,
            &format!("No row contains \"{}\"", find.trim()),
            theme,
        );
        return;
    }
    // `w-[34%]` with a column of air on either side of each.
    let inner = area.width.saturating_sub(2) as usize;
    let key_room = (inner * 34 / 100).max(4);
    let value_room = inner.saturating_sub(key_room + 2);
    let head = Line::from(vec![
        Span::raw(" "),
        Span::raw(fit(&caption("Key", theme).content, key_room)),
        Span::raw("  "),
        caption("Value", theme),
    ])
    .style(theme.dim_text());
    let lines = lines_of(&shown);
    *height = area.height.saturating_sub(1) as usize;
    *offset = (*offset).min(lines.len().saturating_sub(*height));
    let mut out = vec![head];
    for (key, value, _) in lines.iter().skip(*offset).take(*height) {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(cell(key, &needle, key_room, theme.muted_text(), theme));
        spans.push(Span::raw("  "));
        spans.extend(cell(value, &needle, value_room, theme.text(), theme));
        out.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(out), area);
}

/// The number of display rows the table has with `find`, for scrolling to the end.
pub fn row_count(rows: &[Header], find: &str) -> usize {
    lines_of(&visible(rows, find).0).len()
}

/// The keys that scroll a table. True when the key was taken.
pub fn handle_key(key: &KeyEvent, offset: &mut usize, height: usize, total: usize) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let max = total.saturating_sub(height);
    let page = height.max(1);
    let next = match key.code {
        KeyCode::Down | KeyCode::Char('j') if !ctrl => offset.saturating_add(1),
        KeyCode::Up | KeyCode::Char('k') if !ctrl => offset.saturating_sub(1),
        KeyCode::PageDown => offset.saturating_add(page),
        KeyCode::PageUp => offset.saturating_sub(page),
        KeyCode::Char('d') if ctrl => offset.saturating_add(page / 2),
        KeyCode::Char('u') if ctrl => offset.saturating_sub(page / 2),
        KeyCode::Home | KeyCode::Char('g') if !ctrl => 0,
        KeyCode::End | KeyCode::Char('G') if !ctrl => max,
        _ => return false,
    };
    *offset = next.min(max);
    true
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
    fn matches_do_not_overlap_and_odd_lowercase_is_counted_not_marked() {
        assert_eq!(occurrences("aaaa", "aa"), (2, Some(vec![0, 2])));
        assert_eq!(occurrences("AbcABC", "abc"), (2, Some(vec![0, 3])));
        let (count, starts) = occurrences("İx x", "x");
        assert_eq!(count, 2);
        assert!(starts.is_none());
    }

    #[test]
    fn a_value_with_line_breaks_takes_a_row_per_line() {
        let rows = [row("Rules", "mock a\nscript b"), row("Method", "GET")];
        assert_eq!(row_count(&rows, ""), 3);
        assert_eq!(row_count(&rows, "script"), 2);
    }
}
