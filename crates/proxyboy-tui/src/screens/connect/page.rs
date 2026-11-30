//! The page of Connect laid out as rows, before it is drawn: what `div().flex()…` of
//! `crates/proxyboy-app/src/screens/connect/{cards,settings,parts}.rs` lays out, as
//! blocks of styled rows with the controls' places in them. The page is taller than any
//! terminal, so it is built whole and drawn from the scroll offset; the controls' places
//! give the Tab order (the order they were put on the page, card by card as the DOM
//! has them) and what the mouse hits.
//!
//! Text in the cards wraps as the app's paragraphs wrap (by display width, at spaces,
//! a word longer than the line cut, as `break-all` cuts the fingerprint); labels and
//! values in a row are clipped with `…` (D7).

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthChar as _;

use crate::model::connect::ConnectStop;
use crate::model::ui::ConnectPart;
use crate::theme::Theme;
use crate::widgets::{truncate, width};

/// How a control is drawn: a run of the row (a button, a checkbox, a switch), or a
/// widget drawn over the rows it holds (a field, the theme picker's trigger).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hit,
    Field,
    /// A multi-line text area (`widgets::editor`).
    Editor,
    Select,
}

/// A control's place in a block, in the block's rows and columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub stop: ConnectStop,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub kind: Kind,
}

/// Rows of a fixed width, the controls in them and where the parts' headings are.
#[derive(Clone, Debug, Default)]
pub struct Block {
    pub width: u16,
    pub rows: Vec<Vec<Span<'static>>>,
    pub items: Vec<Item>,
    pub heads: Vec<(ConnectPart, u16)>,
}

/// One row being put together, left to right.
#[derive(Clone, Debug, Default)]
pub struct Row {
    spans: Vec<Span<'static>>,
    x: u16,
    items: Vec<(ConnectStop, u16, u16, Kind)>,
}

impl Row {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(mut self, text: impl Into<String>, style: Style) -> Self {
        let text = text.into();
        self.x += width(&text) as u16;
        self.spans.push(Span::styled(text, style));
        self
    }

    pub fn spans(mut self, spans: Vec<Span<'static>>) -> Self {
        for span in spans {
            self.x += span.width() as u16;
            self.spans.push(span);
        }
        self
    }

    /// A control that is a run of the row.
    pub fn stop(mut self, stop: ConnectStop, spans: Vec<Span<'static>>) -> Self {
        let start = self.x;
        self = self.spans(spans);
        self.items.push((stop, start, self.x - start, Kind::Hit));
        self
    }

    /// Spaces up to column `x`.
    pub fn to(self, x: u16) -> Self {
        let pad = x.saturating_sub(self.x) as usize;
        if pad == 0 {
            return self;
        }
        self.text(" ".repeat(pad), Style::new())
    }

    pub fn width(&self) -> u16 {
        self.x
    }
}

impl Block {
    pub fn new(width: u16) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }

    pub fn y(&self) -> u16 {
        self.rows.len() as u16
    }

    pub fn row(&mut self, row: Row) {
        let y = self.y();
        for (stop, x, w, kind) in row.items {
            self.items.push(Item {
                stop,
                x,
                y,
                w,
                h: 1,
                kind,
            });
        }
        self.rows.push(row.spans);
    }

    pub fn blank(&mut self) {
        self.rows.push(Vec::new());
    }

    /// A widget at `x` from this row, `w` wide and `h` rows high; the rows are not
    /// pushed (the caller pushes what is under or beside it).
    pub fn item(&mut self, stop: ConnectStop, x: u16, w: u16, h: u16, kind: Kind) {
        let y = self.y();
        self.items.push(Item {
            stop,
            x,
            y,
            w,
            h,
            kind,
        });
    }

    /// The heading of a part is on the next row.
    pub fn head(&mut self, part: ConnectPart) {
        let y = self.y();
        self.heads.push((part, y));
    }

    /// Styled runs wrapped to the block's width after `indent` columns.
    pub fn runs(&mut self, indent: u16, runs: &[(String, Style)]) {
        let room = self.width.saturating_sub(indent) as usize;
        for line in wrap_runs(runs, room) {
            self.row(Row::new().to(indent).spans(line));
        }
    }

    pub fn para(&mut self, indent: u16, text: impl Into<String>, style: Style) {
        self.runs(indent, &[(text.into(), style)]);
    }

    /// `other` below what is here, `dx` columns in.
    pub fn extend(&mut self, other: Block, dx: u16) {
        let dy = self.y();
        self.items.extend(other.items.into_iter().map(|item| Item {
            x: item.x + dx,
            y: item.y + dy,
            ..item
        }));
        self.heads
            .extend(other.heads.into_iter().map(|(part, y)| (part, y + dy)));
        for row in other.rows {
            let mut spans = Vec::new();
            if dx > 0 {
                spans.push(Span::raw(" ".repeat(dx as usize)));
            }
            spans.extend(row);
            self.rows.push(spans);
        }
    }

    /// The rows and height of a control, in the block.
    pub fn place(&self, stop: ConnectStop) -> Option<(u16, u16)> {
        self.items
            .iter()
            .find(|item| item.stop == stop)
            .map(|item| (item.y, item.h))
    }

    pub fn head_y(&self, part: ConnectPart) -> Option<u16> {
        self.heads.iter().find(|(p, _)| *p == part).map(|(_, y)| *y)
    }

    /// The controls in the order they were put on the page, each once.
    pub fn order(&self) -> Vec<ConnectStop> {
        let mut seen = Vec::new();
        for item in &self.items {
            if !seen.contains(&item.stop) {
                seen.push(item.stop);
            }
        }
        seen
    }
}

/// Blocks side by side, `gap` columns apart, in a block as tall as the tallest.
pub fn beside(blocks: Vec<Block>, gap: u16) -> Block {
    let height = blocks.iter().map(|b| b.rows.len()).max().unwrap_or(0);
    let width =
        blocks.iter().map(|b| b.width).sum::<u16>() + gap * (blocks.len().saturating_sub(1) as u16);
    let mut out = Block::new(width);
    out.rows = vec![Vec::new(); height];
    let mut x = 0;
    let count = blocks.len();
    for (i, block) in blocks.into_iter().enumerate() {
        out.items.extend(block.items.iter().map(|item| Item {
            x: item.x + x,
            ..*item
        }));
        out.heads.extend(block.heads.iter().copied());
        let room = if i + 1 < count { block.width + gap } else { 0 };
        let mut rows = block.rows.into_iter();
        for row in out.rows.iter_mut() {
            let spans = rows.next().unwrap_or_default();
            let used: usize = spans.iter().map(Span::width).sum();
            row.extend(spans);
            if room > 0 {
                row.push(Span::raw(" ".repeat((room as usize).saturating_sub(used))));
            }
        }
        x += block.width + gap;
    }
    out
}

/// `ConnectCard` and the settings' fieldsets: a rounded border on the panel around
/// `body`, the note pushed to the bottom (`mt-auto`) so the notes of a row of cards line
/// up, `inner` rows inside at least. `body` and `note` are two columns narrower each
/// side than the card.
pub fn card(theme: &Theme, body: Block, note: Option<Block>, inner: u16, width: u16) -> Block {
    let iw = width.saturating_sub(4) as usize;
    let panel = Style::new().bg(theme.panel);
    let border = theme.border().bg(theme.panel);
    let body_h = body.y();
    let note_h = note.as_ref().map_or(0, |n| n.y() + 1);
    let fill = inner.saturating_sub(body_h + note_h);
    let mut content = Block::new(iw as u16);
    content.extend(body, 0);
    for _ in 0..fill {
        content.blank();
    }
    if let Some(note) = note {
        content.blank();
        content.extend(note, 0);
    }
    let mut out = Block::new(width);
    let line = "─".repeat(width.saturating_sub(2) as usize);
    out.rows
        .push(vec![Span::styled(format!("╭{line}╮"), border)]);
    for row in content.rows {
        let used: usize = row.iter().map(Span::width).sum();
        let mut spans = vec![Span::styled("│ ", border)];
        spans.extend(
            row.into_iter()
                .map(|span| Span::styled(span.content, panel.patch(span.style))),
        );
        spans.push(Span::styled(" ".repeat(iw.saturating_sub(used)), panel));
        spans.push(Span::styled(" │", border));
        out.rows.push(spans);
    }
    out.rows
        .push(vec![Span::styled(format!("╰{line}╯"), border)]);
    out.items = content
        .items
        .into_iter()
        .map(|item| Item {
            x: item.x + 2,
            y: item.y + 1,
            ..item
        })
        .collect();
    out.heads = content
        .heads
        .into_iter()
        .map(|(part, y)| (part, y + 1))
        .collect();
    out
}

/// The rows a card's body and note take inside it.
pub fn inner_height(body: &Block, note: Option<&Block>) -> u16 {
    body.y() + note.map_or(0, |n| n.y() + 1)
}

/// How many columns of at least `min` columns, `gap` apart, fit `width` for `items`:
/// `grid-cols-[repeat(auto-fit,minmax(min(300px,100%),1fr))]` in columns.
pub fn columns(width: u16, items: usize, min: u16, gap: u16) -> u16 {
    let fit = (width + gap) / (min + gap);
    fit.clamp(1, items.max(1) as u16)
}

/// `text` clipped to `max` columns, as one span.
pub fn clipped(text: &str, max: u16, style: Style) -> Span<'static> {
    Span::styled(truncate(text, max as usize), style)
}

/// Bold, as `font-semibold` headings are.
pub fn bold(style: Style) -> Style {
    style.add_modifier(Modifier::BOLD)
}

type Styled = Vec<(char, Style)>;

fn styled_width(chars: &[(char, Style)]) -> usize {
    chars.iter().map(|(c, _)| c.width().unwrap_or(0)).sum()
}

/// Runs of styled text broken into lines of at most `max` columns at spaces, as a
/// paragraph of the app wraps: spaces collapse, a newline breaks, a word longer than a
/// line is cut by display width. A space between two runs of one style keeps it (a
/// link's underline goes on under the space).
pub fn wrap_runs(runs: &[(String, Style)], max: usize) -> Vec<Vec<Span<'static>>> {
    if max == 0 {
        return Vec::new();
    }
    // Words, and None for a newline.
    let mut words: Vec<Option<Styled>> = Vec::new();
    let mut word: Styled = Vec::new();
    for (text, style) in runs {
        for ch in text.chars() {
            match ch {
                '\n' => {
                    if !word.is_empty() {
                        words.push(Some(std::mem::take(&mut word)));
                    }
                    words.push(None);
                }
                ' ' => {
                    if !word.is_empty() {
                        words.push(Some(std::mem::take(&mut word)));
                    }
                }
                _ => word.push((ch, *style)),
            }
        }
    }
    if !word.is_empty() {
        words.push(Some(word));
    }

    let mut lines: Vec<Styled> = Vec::new();
    let mut line: Styled = Vec::new();
    for word in words {
        let Some(mut word) = word else {
            lines.push(std::mem::take(&mut line));
            continue;
        };
        let used = styled_width(&line);
        let w = styled_width(&word);
        if used > 0 && used + 1 + w <= max {
            let before = line.last().map(|(_, s)| *s);
            let after = word.first().map(|(_, s)| *s);
            let space = if before == after {
                before.unwrap_or_default()
            } else {
                Style::new()
            };
            line.push((' ', space));
            line.extend(word);
            continue;
        }
        if used > 0 {
            lines.push(std::mem::take(&mut line));
        }
        while styled_width(&word) > max {
            let mut cols = 0;
            let mut cut = 0;
            for (i, (ch, _)) in word.iter().enumerate() {
                let cw = ch.width().unwrap_or(0);
                if cols + cw > max {
                    break;
                }
                cols += cw;
                cut = i + 1;
            }
            let cut = cut.max(1);
            let rest = word.split_off(cut);
            lines.push(word);
            word = rest;
        }
        line = word;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines.into_iter().map(spans_of).collect()
}

/// Characters of one line as spans, a span per run of one style.
fn spans_of(line: Styled) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut text = String::new();
    let mut style: Option<Style> = None;
    for (ch, s) in line {
        if style.is_some_and(|current| current != s) {
            spans.push(Span::styled(
                std::mem::take(&mut text),
                style.unwrap_or_default(),
            ));
        }
        style = Some(s);
        // A no-break space holds its words together and shows as a space (D7).
        text.push(if ch == '\u{a0}' { ' ' } else { ch });
    }
    if !text.is_empty() {
        spans.push(Span::styled(text, style.unwrap_or_default()));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Color;

    fn text(lines: &[Vec<Span>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn runs_wrap_at_spaces_and_keep_their_styles() {
        let fg = Style::new().fg(Color::White);
        let runs = [
            ("By hand: Wi-Fi proxy ".to_string(), Style::new()),
            ("192.168.1.20:9090".to_string(), fg),
            (" on a device.".to_string(), Style::new()),
        ];
        let lines = wrap_runs(&runs, 24);
        assert_eq!(
            text(&lines),
            ["By hand: Wi-Fi proxy", "192.168.1.20:9090 on a", "device."]
        );
        assert_eq!(lines[1][0].style, fg);
        assert_eq!(lines[1][0].content, "192.168.1.20:9090");
    }

    #[test]
    fn a_long_word_is_cut_and_a_newline_breaks() {
        let lines = wrap_runs(&[("SHA-256\u{a0}AABBCCDDEE\nnext".into(), Style::new())], 8);
        assert_eq!(text(&lines), ["SHA-256 ", "AABBCCDD", "EE", "next"]);
        assert!(wrap_runs(&[("x".into(), Style::new())], 0).is_empty());
    }

    #[test]
    fn columns_fit_the_width_and_never_leave_empty_tracks() {
        assert_eq!(columns(198, 4, 40, 2), 4);
        assert_eq!(columns(118, 4, 40, 2), 2);
        assert_eq!(columns(78, 4, 40, 2), 1);
        assert_eq!(columns(198, 3, 40, 2), 3);
        assert_eq!(columns(10, 3, 40, 2), 1);
    }

    #[test]
    fn blocks_side_by_side_keep_their_controls_in_place() {
        let mut a = Block::new(10);
        a.row(Row::new().text("a", Style::new()));
        let mut b = Block::new(8);
        b.blank();
        b.row(
            Row::new()
                .text("x ", Style::new())
                .stop(ConnectStop::Save, vec![Span::raw("[s]")]),
        );
        let both = beside(vec![a, b], 2);
        assert_eq!(both.width, 20);
        assert_eq!(both.rows.len(), 2);
        assert_eq!(
            both.items,
            [Item {
                stop: ConnectStop::Save,
                x: 14,
                y: 1,
                w: 3,
                h: 1,
                kind: Kind::Hit
            }]
        );
    }
}
