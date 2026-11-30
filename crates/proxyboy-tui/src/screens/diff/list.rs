//! The rows of a comparison, side by side. Port of
//! `crates/proxyboy-app/src/screens/diff/list.rs` (DiffList.tsx).
//!
//! A row is its number, the left line, the glyph of its kind and the right line, one
//! terminal row each; a long value is cut with `…` (D7). Only the rows in view are built
//! (the app's `uniform_list`). The outline the app draws round the current difference
//! cannot be drawn without moving columns, so its rows carry a wire `▸` in the number
//! column instead. The app's `−` and `⋯` are outside D7's glyphs: `-` and `…` here. The
//! row's tooltip (its whole lines and its path) has no hover to show on; the bar under
//! the card shows the current difference's path.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_logic::diff_parts::Item;
use proxyboy_logic::json_diff::{changed_span, scalar_json, DiffRow, LineToken, RowKind};

use crate::model::compare::Compare;
use crate::theme::Theme;
use crate::widgets::{cols, width};

/// The glyph column between the halves (`GLYPH_WIDTH`).
pub const GLYPH_WIDTH: u16 = 3;

/// The line-number column (`NUMBER_WIDTH`): the current difference's mark, the number
/// right-aligned, a space.
pub fn number_width(rows: usize) -> u16 {
    rows.max(1).to_string().len().max(2) as u16 + 2
}

/// `a` with `t` of `b` over it, the terminal's stand-in for the CSS's alpha colours.
/// Colours that are not true colour (a 256-colour terminal) keep `a`.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    match (a, b) {
        (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => {
            let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
            Color::Rgb(m(ar, br), m(ag, bg), m(ab, bb))
        }
        _ => a,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Half {
    Left,
    Right,
}

/// The columns of a row in `area`: number, left, glyph, right.
pub fn columns(area: Rect, number: u16) -> [Rect; 4] {
    let rest = area.width.saturating_sub(number + GLYPH_WIDTH);
    let left = rest / 2;
    let right = rest - left;
    [
        cols(area, 0, number),
        cols(area, number, left),
        cols(area, number + left, GLYPH_WIDTH),
        cols(area, number + left + GLYPH_WIDTH, right),
    ]
}

/// The rows in view, from `compare.offset`, in `area`.
pub fn draw(f: &mut Frame, area: Rect, compare: &Compare, theme: &Theme) {
    let Some(diff) = &compare.diff else {
        return;
    };
    let number = number_width(diff.rows.len());
    let current = (compare.current < diff.differences.len()).then_some(compare.current);
    for (y, item) in compare
        .items
        .iter()
        .skip(compare.offset)
        .take(area.height as usize)
        .enumerate()
    {
        let line = Rect::new(area.x, area.y + y as u16, area.width, 1);
        match *item {
            Item::Row { row } => {
                let r = &diff.rows[row];
                let ring = current.is_some() && r.diff == current;
                row_view(f, line, r, row, number, ring, theme);
            }
            Item::Fold { from, to } => {
                let text = format!("… Show {} unchanged lines", to - from);
                let style = Style::new().fg(theme.faint).bg(theme.stripe);
                f.buffer_mut().set_style(line, style);
                let w = width(&text) as u16;
                let x = line.x + line.width.saturating_sub(w) / 2;
                f.render_widget(
                    Paragraph::new(Span::styled(
                        crate::widgets::truncate(&text, line.width as usize),
                        style,
                    )),
                    Rect::new(x, line.y, line.width.min(w), 1),
                );
            }
        }
    }
}

fn row_view(
    f: &mut Frame,
    area: Rect,
    row: &DiffRow,
    index: usize,
    number: u16,
    ring: bool,
    theme: &Theme,
) {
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
    let [num, left, glyph, right] = columns(area, number);
    let digits = (index + 1).to_string();
    let pad = (num.width as usize).saturating_sub(digits.len() + 2);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                if ring { "▸" } else { " " },
                Style::new().fg(theme.wire).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{}{digits} ", " ".repeat(pad)), theme.dim_text()),
        ])),
        num,
    );
    half(f, left, row, Half::Left, span, theme);
    let (mark, color) = match row.kind {
        RowKind::Same => (" ", theme.fg),
        RowKind::Added => ("+", theme.fg),
        RowKind::Removed => ("-", theme.err),
        RowKind::Changed => ("~", theme.wire),
    };
    f.render_widget(
        Paragraph::new(Span::styled(
            format!(" {mark} "),
            Style::new().fg(color).add_modifier(Modifier::BOLD),
        )),
        glyph,
    );
    half(f, right, row, Half::Right, span, theme);
}

/// One half of a row; the colours follow from the row's kind.
fn half(
    f: &mut Frame,
    area: Rect,
    row: &DiffRow,
    side: Half,
    span: Option<(usize, usize)>,
    theme: &Theme,
) {
    let line = if side == Half::Left {
        row.left.as_ref()
    } else {
        row.right.as_ref()
    };
    let Some(line) = line else {
        f.buffer_mut().set_style(area, Style::new().bg(theme.bg));
        return;
    };
    let base = match row.kind {
        RowKind::Removed => Style::new()
            .fg(theme.err)
            .bg(theme.err_bg)
            .add_modifier(Modifier::CROSSED_OUT),
        RowKind::Added => Style::new()
            .fg(theme.fg)
            .bg(mix(theme.panel, theme.fg, 0.12))
            .add_modifier(Modifier::BOLD),
        RowKind::Changed if side == Half::Right => Style::new()
            .fg(theme.fg)
            .bg(theme.wire_bg)
            .add_modifier(Modifier::BOLD),
        RowKind::Changed => Style::new().fg(theme.fg).bg(theme.wire_bg),
        RowKind::Same => Style::new().fg(theme.muted),
    };
    f.buffer_mut().set_style(area, base);

    // A line as JSON text; two columns of indent per level, a column of air before it.
    let mut text = format!(" {}", "  ".repeat(line.indent));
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
    let mut spans = vec![(text.clone(), base)];
    if let (Some((start, end)), LineToken::Scalar(_)) = (span, &line.token) {
        let range = value_at + start..value_at + value.len() - end;
        if !range.is_empty() {
            // `rounded-sm bg-wire/25`
            let marked = base.bg(mix(theme.wire_bg, theme.wire, 0.25));
            spans = vec![
                (text[..range.start].to_string(), base),
                (text[range.clone()].to_string(), marked),
                (text[range.end..].to_string(), base),
            ];
        }
    }
    f.render_widget(
        Paragraph::new(Line::from(clip(spans, area.width as usize))),
        area,
    );
}

/// Styled runs cut to `max` columns, ending in `…` when something was cut.
pub fn clip(spans: Vec<(String, Style)>, max: usize) -> Vec<Span<'static>> {
    let total: usize = spans.iter().map(|(t, _)| width(t)).sum();
    if total <= max {
        return spans.into_iter().map(|(t, s)| Span::styled(t, s)).collect();
    }
    let mut out = Vec::new();
    let mut used = 0;
    let room = max.saturating_sub(1);
    let mut last = Style::new();
    for (text, style) in spans {
        last = style;
        let w = width(&text);
        if used + w <= room {
            used += w;
            out.push(Span::styled(text, style));
            continue;
        }
        let cut = crate::widgets::truncate(&text, room - used + 1);
        let cut = cut.trim_end_matches('…').to_string();
        out.push(Span::styled(cut, style));
        break;
    }
    if max > 0 {
        out.push(Span::styled("…", last));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_keeps_the_styles_and_ends_in_an_ellipsis() {
        let s = Style::new();
        let spans = clip(vec![("abc".into(), s), ("defg".into(), s)], 5);
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "abcd…");
        let spans = clip(vec![("abc".into(), s)], 3);
        assert_eq!(spans.len(), 1);
    }

    #[test]
    fn mixing_true_colours() {
        assert_eq!(
            mix(Color::Rgb(0, 0, 0), Color::Rgb(200, 100, 0), 0.5),
            Color::Rgb(100, 50, 0)
        );
        assert_eq!(
            mix(Color::Indexed(1), Color::Rgb(0, 0, 0), 0.5),
            Color::Indexed(1)
        );
    }

    #[test]
    fn the_number_column_fits_the_biggest_number() {
        assert_eq!(number_width(9), 4);
        assert_eq!(number_width(120), 5);
    }
}
