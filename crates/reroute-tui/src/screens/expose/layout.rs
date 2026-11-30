//! How the port's form and the pair panel are laid out: a column of items, each a block
//! of lines or a row of controls, measured before it is drawn so the editor's column can
//! scroll through it row by row. Text is wrapped here by display width (D7), with the
//! colour of each run kept, since the app's paragraphs mix plain and mono runs.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::UnicodeWidthChar as _;

use super::{ExposeState, ExposeStop, FieldId, SelectId};
use crate::theme::Theme;
use crate::widgets::button::Button;
use crate::widgets::checkbox::Checkbox;
use crate::widgets::{truncate, width};

/// The colour of a run, read from the theme as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Text,
    Bold,
    Muted,
    Faint,
    Warn,
    /// `text-signal-fg font-semibold`: the lime part of an address.
    Signal,
    /// The focus ring of a control drawn as text.
    Wire,
    /// `border-line`: a table's frame, a rule.
    Line,
    /// `border-strong`: the dashed box where a code cannot be.
    Strong,
    /// `bg-signal text-on-signal`: the `pair` tag.
    Tag,
    /// The pairing code: black on white whatever the theme.
    Qr,
}

impl Tone {
    fn style(self, theme: &Theme) -> Style {
        match self {
            Tone::Text => theme.text(),
            Tone::Bold => theme.text().add_modifier(Modifier::BOLD),
            Tone::Muted => theme.muted_text(),
            Tone::Faint => theme.dim_text(),
            Tone::Warn => theme.warn_text(),
            Tone::Signal => Style::new()
                .fg(theme.signal_fg)
                .add_modifier(Modifier::BOLD),
            Tone::Wire => theme.focused_border(),
            Tone::Line => theme.border(),
            Tone::Strong => theme.strong_border(),
            Tone::Tag => theme.tag(),
            Tone::Qr => {
                use ratatui::style::Color;
                // A terminal without true colour gets the cube's own black and white.
                if matches!(theme.bg, Color::Indexed(_)) {
                    Style::new().fg(Color::Indexed(16)).bg(Color::Indexed(231))
                } else {
                    Style::new()
                        .fg(Color::Rgb(0, 0, 0))
                        .bg(Color::Rgb(255, 255, 255))
                }
            }
        }
    }
}

/// A run of text in a tone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run(pub String, pub Tone);

pub fn run(text: impl Into<String>, tone: Tone) -> Run {
    Run(text.into(), tone)
}

/// A line of runs.
pub type Text = Vec<Run>;

pub fn text_width(line: &[Run]) -> u16 {
    line.iter().map(|r| width(&r.0)).sum::<usize>() as u16
}

/// What a cell of a row holds.
pub enum Ctl {
    Field(FieldId),
    Select(SelectId),
    Button(Button),
    /// "Reaches", the state's own, so a click finds the segment it fell on.
    Reach,
    Checkbox(Checkbox),
    Text(Text),
}

pub struct Cell {
    pub x: u16,
    pub w: u16,
    pub ctl: Ctl,
    /// The stop it is, for a click.
    pub stop: Option<ExposeStop>,
}

pub fn cell(x: u16, w: u16, ctl: Ctl, stop: Option<ExposeStop>) -> Cell {
    Cell { x, w, ctl, stop }
}

pub enum Item {
    /// Lines of text, each indented by its own columns; a click on them presses `stop`.
    Lines(Vec<(u16, Text)>, Option<ExposeStop>),
    /// One row of controls.
    Row(Vec<Cell>),
}

impl Item {
    pub fn height(&self) -> u16 {
        match self {
            Item::Lines(lines, _) => lines.len() as u16,
            Item::Row(_) => 1,
        }
    }

    fn has(&self, stop: ExposeStop) -> bool {
        match self {
            Item::Lines(_, s) => *s == Some(stop),
            Item::Row(cells) => cells.iter().any(|c| c.stop == Some(stop)),
        }
    }
}

/// A blank row.
pub fn gap() -> Item {
    Item::Lines(vec![(0, Vec::new())], None)
}

/// Lines from `lines`, at `indent`.
pub fn lines(indent: u16, lines: Vec<Text>, stop: Option<ExposeStop>) -> Item {
    Item::Lines(lines.into_iter().map(|l| (indent, l)).collect(), stop)
}

/// `text` wrapped in `room` columns at `indent`.
pub fn paragraph(indent: u16, runs: Text, room: u16) -> Item {
    lines(indent, wrap(&runs, room.saturating_sub(indent)), None)
}

/// A caption: small, upper-cased, faint.
pub fn caption(text: &str) -> Item {
    lines(0, vec![vec![run(text.to_uppercase(), Tone::Faint)]], None)
}

pub fn height(items: &[Item]) -> u16 {
    items.iter().map(Item::height).sum()
}

/// The rows of the item holding `stop`, from the top of the column.
pub fn span(items: &[Item], stop: ExposeStop) -> Option<(u16, u16)> {
    let mut y = 0;
    for item in items {
        let h = item.height();
        if item.has(stop) {
            return Some((y, y + h));
        }
        y += h;
    }
    None
}

/// Runs broken into lines of at most `room` columns at spaces, each run keeping its
/// tone; a word longer than the line is cut by display width.
pub fn wrap(runs: &[Run], room: u16) -> Vec<Text> {
    let room = room.max(1) as usize;
    // Words with their tone, and whether a space came before each.
    let mut words: Vec<(String, Tone, bool)> = Vec::new();
    let mut space = false;
    for Run(text, tone) in runs {
        let mut word = String::new();
        for ch in text.chars() {
            if ch == ' ' {
                if !word.is_empty() {
                    words.push((std::mem::take(&mut word), *tone, space));
                }
                space = true;
            } else {
                word.push(ch);
            }
        }
        if !word.is_empty() {
            words.push((word, *tone, space));
            space = false;
        }
    }
    let mut out: Vec<Text> = Vec::new();
    let mut line: Text = Vec::new();
    let mut used = 0;
    let push = |line: &mut Text, text: &str, tone: Tone| match line.last_mut() {
        Some(Run(last, t)) if *t == tone => last.push_str(text),
        _ => line.push(run(text, tone)),
    };
    for (word, tone, spaced) in words {
        let w = width(&word);
        let sep = usize::from(spaced && used > 0);
        if used > 0 && used + sep + w > room {
            out.push(std::mem::take(&mut line));
            used = 0;
        } else if sep == 1 {
            push(&mut line, " ", tone);
            used += 1;
        }
        // Longer than a line: cut where the line ends, again and again.
        let mut rest = word.as_str();
        while used + width(rest) > room {
            let mut cut = 0;
            let mut cols = 0;
            for (i, ch) in rest.char_indices() {
                let cw = ch.width().unwrap_or(0);
                if used + cols + cw > room {
                    break;
                }
                cols += cw;
                cut = i + ch.len_utf8();
            }
            if cut == 0 {
                // Not even one character fits a line of its own: it is drawn clipped.
                if used == 0 {
                    break;
                }
                out.push(std::mem::take(&mut line));
                used = 0;
                continue;
            }
            push(&mut line, &rest[..cut], tone);
            out.push(std::mem::take(&mut line));
            used = 0;
            rest = &rest[cut..];
        }
        if !rest.is_empty() {
            push(&mut line, rest, tone);
            used += width(rest);
        }
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}

/// A line centred in `room` columns.
pub fn centred(line: Text, room: u16) -> (u16, Text) {
    ((room.saturating_sub(text_width(&line))) / 2, line)
}

fn to_line(text: &[Run], max: u16, theme: &Theme) -> Line<'static> {
    let mut left = max as usize;
    let mut spans = Vec::new();
    for Run(t, tone) in text {
        if left == 0 {
            break;
        }
        let shown = truncate(t, left);
        left = left.saturating_sub(width(&shown));
        spans.push(Span::styled(shown, tone.style(theme)));
    }
    Line::from(spans)
}

/// Draws the rows of `items` from row `skip` into `area`. An item cut by the top or the
/// bottom shows the lines that fit; a row of controls shows only whole. Gives where each
/// control went, for clicks.
pub fn draw(
    f: &mut Frame,
    area: Rect,
    skip: u16,
    items: &[Item],
    state: &ExposeState,
    theme: &Theme,
) -> Vec<(Rect, ExposeStop)> {
    let mut hits = Vec::new();
    let mut y: u16 = 0;
    for item in items {
        let h = item.height();
        let (top, bottom) = (y, y + h);
        y = bottom;
        if bottom <= skip {
            continue;
        }
        if top >= skip + area.height {
            break;
        }
        match item {
            Item::Lines(lines, stop) => {
                for (i, (indent, text)) in lines.iter().enumerate() {
                    let row = top + i as u16;
                    if row < skip || row >= skip + area.height {
                        continue;
                    }
                    let at = Rect::new(
                        area.x + indent.min(&area.width),
                        area.y + row - skip,
                        area.width.saturating_sub(*indent),
                        1,
                    );
                    f.render_widget(Paragraph::new(to_line(text, at.width, theme)), at);
                    if let Some(stop) = stop {
                        let w = text_width(text).min(at.width);
                        hits.push((Rect::new(at.x, at.y, w, 1), *stop));
                    }
                }
            }
            Item::Row(cells) => {
                let row = area.y + top - skip;
                for c in cells {
                    if c.x >= area.width {
                        continue;
                    }
                    let at = Rect::new(area.x + c.x, row, c.w.min(area.width - c.x), 1);
                    match &c.ctl {
                        Ctl::Field(id) => {
                            if let Some(field) = state.field(*id) {
                                field.draw(f, at, theme);
                            }
                        }
                        Ctl::Select(id) => state.select(*id).draw(f, at, theme),
                        Ctl::Button(b) => b.draw(f, at, theme),
                        Ctl::Reach => state.reach.draw(f, at, theme),
                        Ctl::Checkbox(c) => c.draw(f, at, theme),
                        Ctl::Text(text) => {
                            f.render_widget(Paragraph::new(to_line(text, at.width, theme)), at)
                        }
                    }
                    if let Some(stop) = c.stop {
                        hits.push((at, stop));
                    }
                }
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(lines: &[Text]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.iter().map(|r| r.0.as_str()).collect())
            .collect()
    }

    #[test]
    fn runs_wrap_at_spaces_and_keep_their_tones() {
        let runs = vec![
            run("A request carrying ", Tone::Muted),
            run("X-Target: <value>", Tone::Text),
            run(" goes on.", Tone::Muted),
        ];
        let lines = wrap(&runs, 20);
        assert_eq!(
            plain(&lines),
            ["A request carrying", "X-Target: <value>", "goes on."]
        );
        assert_eq!(lines[1][0].1, Tone::Text);
        // A word longer than the line is cut.
        let lines = wrap(&[run("http://192.168.1.20:8888/x", Tone::Text)], 10);
        assert_eq!(plain(&lines), ["http://192", ".168.1.20:", "8888/x"]);
        assert_eq!(plain(&wrap(&[], 10)), [""]);
    }
}
