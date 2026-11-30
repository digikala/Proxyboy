//! `ScriptConsole` of `crates/proxyboy-app/src/screens/script/console.rs`
//! (ScriptConsole.tsx): what one script logged, newest at the bottom, refreshed while it
//! is shown.
//!
//! The engine keeps one console for all scripts; the screen asks it every 700 ms (seven
//! ticks of the loop) for the lines after the last it saw and keeps those of its rule, at
//! most 500. New lines bring the view to the end while it is at the end, as the TSX's
//! `pinnedToBottom` does within 24 px (one row here). The list shows at most 10 rows
//! (`max-h-[240px]` of 24 px rows) and scrolls by row.
//!
//! A message wraps in full in its column (`whitespace-pre-wrap`), by display width
//! through `widgets::wrap`, its line breaks kept; the time, the level and the origin
//! stand on its first row. What differs: runs of spaces in a message collapse as `wrap`
//! makes them; the origin's tooltip has no hover.

use std::cell::Cell;

use proxyboy_core::script::ScriptLogEntry;
use proxyboy_core::TraceLevel;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::parts::origin;
use crate::theme::Theme;
use crate::widgets::level_badge::level_color;
use crate::widgets::{truncate, width, wrap};

/// How often the console asks the engine for new lines while the screen is open: the
/// app's 700 ms in ticks of the loop.
pub const POLL_TICKS: u64 = 700 / crate::model::TICK_MS;
pub const MAX_LINES: usize = 500;
/// The rows the list shows before it scrolls.
pub const MAX_ROWS: usize = 10;

pub const EMPTY: &str = "Nothing logged yet: what the script passes to console.log(), and the errors it throws, show here.";

/// The console of one rule.
#[derive(Clone, Debug)]
pub struct Console {
    pub rule_id: String,
    pub entries: Vec<ScriptLogEntry>,
    pub last_seq: u64,
    /// The first row in view (a wrapped message takes several).
    pub offset: usize,
    /// At the end: new lines keep the view there.
    pub follow: bool,
    /// The columns inside the card at the last layout, which the rows are counted at
    /// (0 before the first: a row per line).
    width: Cell<u16>,
}

impl Default for Console {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl Console {
    pub fn new(rule_id: String) -> Self {
        Console {
            rule_id,
            entries: Vec::new(),
            last_seq: 0,
            offset: 0,
            follow: true,
            width: Cell::new(0),
        }
    }

    /// The rows all the lines take at the last width.
    fn total_rows(&self) -> usize {
        let w = self.width.get();
        if w == 0 {
            return self.entries.len();
        }
        self.entries
            .iter()
            .map(|entry| entry_rows(entry, w as usize))
            .sum()
    }

    pub fn max_offset(&self) -> usize {
        self.total_rows().saturating_sub(MAX_ROWS)
    }

    /// The lines after `last_seq`: those of this rule join the end, the oldest go past
    /// `MAX_LINES`. True when the list changed.
    pub fn take(&mut self, fresh: Vec<ScriptLogEntry>) -> bool {
        let Some(last) = fresh.last() else {
            return false;
        };
        self.last_seq = last.seq;
        let before = self.entries.len();
        let rule_id = self.rule_id.clone();
        self.entries
            .extend(fresh.into_iter().filter(|entry| entry.rule_id == rule_id));
        if self.entries.len() == before {
            return false;
        }
        let over = self.entries.len().saturating_sub(MAX_LINES);
        if over > 0 {
            self.entries.drain(..over);
            self.offset = self.offset.saturating_sub(over);
        }
        if self.follow {
            self.offset = self.max_offset();
        }
        true
    }

    /// Empties this console; the engine's is emptied by the caller. Lines already seen
    /// are not asked for again.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.offset = 0;
        self.follow = true;
    }

    /// Moves the view by `rows`; at the end it follows again.
    pub fn scroll(&mut self, rows: isize) {
        // Following, the view is at the end whatever the width did to the rows.
        let from = if self.follow {
            self.max_offset()
        } else {
            self.offset
        };
        let to = (from as isize + rows).clamp(0, self.max_offset() as isize);
        self.offset = to as usize;
        self.follow = self.offset == self.max_offset();
    }

    pub fn scroll_to(&mut self, end: bool) {
        self.offset = if end { self.max_offset() } else { 0 };
        self.follow = end;
    }

    /// The rows of the list (or of the empty line) at `width` columns inside the card.
    pub fn body_rows(&self, width: u16) -> u16 {
        self.set_width(width);
        if self.entries.is_empty() {
            crate::widgets::wrap(EMPTY, (width as usize).max(1)).len() as u16
        } else {
            self.total_rows().min(MAX_ROWS) as u16
        }
    }

    /// A new width counts the rows again; the view keeps to the end while following.
    fn set_width(&self, width: u16) {
        self.width.set(width);
    }

    /// The rows in view, each `width` columns wide.
    pub fn lines(&self, width: u16, theme: &Theme) -> Vec<Line<'static>> {
        self.set_width(width);
        if self.entries.is_empty() {
            return crate::widgets::wrap(EMPTY, (width as usize).max(1))
                .into_iter()
                .map(|line| Line::styled(line, theme.dim_text()))
                .collect();
        }
        let offset = if self.follow {
            self.max_offset()
        } else {
            self.offset.min(self.max_offset())
        };
        let mut out = Vec::new();
        let mut row_at = 0;
        for entry in &self.entries {
            let n = entry_rows(entry, width as usize);
            if row_at + n <= offset {
                row_at += n;
                continue;
            }
            let rows = rows(entry, width as usize, theme);
            let skip = offset.saturating_sub(row_at);
            out.extend(rows.into_iter().skip(skip));
            row_at += n;
            if out.len() >= MAX_ROWS {
                break;
            }
        }
        out.truncate(MAX_ROWS);
        out
    }
}

const TIME: usize = 12;
const LEVEL: usize = 5;

/// The columns of a line's parts at `w`: the message's and the origin's.
fn columns(entry: &ScriptLogEntry, w: usize) -> (usize, usize) {
    let rest = w.saturating_sub(TIME + 1 + LEVEL + 1);
    let origin_w = width(&origin(entry)).min(26).min(rest / 2);
    let message_w = rest.saturating_sub(if origin_w > 0 { origin_w + 1 } else { 0 });
    (message_w, origin_w)
}

/// The message's rows at its column's width: wrapped in full, its line breaks kept.
fn message_lines(entry: &ScriptLogEntry, message_w: usize) -> Vec<String> {
    let message: String = entry
        .message
        .chars()
        .filter(|c| *c != '\r')
        .map(|c| if c != '\n' && c.is_control() { ' ' } else { c })
        .collect();
    let mut lines = wrap(&message, message_w);
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// The rows a line takes at `w`.
fn entry_rows(entry: &ScriptLogEntry, w: usize) -> usize {
    message_lines(entry, columns(entry, w).0).len()
}

/// `LEVEL_CLASS`, through the trace levels' colours: warn and error in theirs, the rest
/// muted.
fn level(level: &str) -> TraceLevel {
    match level {
        "warn" => TraceLevel::Warn,
        "error" => TraceLevel::Error,
        _ => TraceLevel::Debug,
    }
}

/// `MESSAGE_CLASS`: the message of a warning or an error takes its level's colour; the
/// rest is plain text.
fn message_style(level_: &str, theme: &Theme) -> Style {
    match level_ {
        "warn" => theme.warn_text(),
        "error" => theme.err_text(),
        _ => theme.text(),
    }
}

/// The local clock of a line; UTC in tests so snapshots do not depend on the machine.
fn clock(ms: u64) -> String {
    #[cfg(test)]
    return proxyboy_logic::format::format_clock(ms, &chrono::Utc);
    #[cfg(not(test))]
    proxyboy_logic::format::format_clock_local(ms)
}

/// `grid-cols-[96px_44px_minmax(0,1fr)_auto]`: the time in faint, the level semibold in
/// its colour, the message wrapped in its column, and where it came from in faint at the
/// right (`max-w-[260px] truncate`), on the first row.
fn rows(entry: &ScriptLogEntry, w: usize, theme: &Theme) -> Vec<Line<'static>> {
    let time = truncate(&clock(entry.time), TIME.min(w));
    let level_text = format!("{:<LEVEL$}", truncate(&entry.level, LEVEL));
    let origin_text = origin(entry);
    let (message_w, origin_w) = columns(entry, w);
    let mut messages = message_lines(entry, message_w).into_iter();
    let message = truncate(&messages.next().unwrap_or_default(), message_w);
    let pad = message_w.saturating_sub(width(&message));
    let mut spans = vec![
        Span::styled(time, theme.dim_text()),
        Span::raw(" "),
        Span::styled(
            level_text,
            Style::new()
                .fg(level_color(level(&entry.level), theme))
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(message, message_style(&entry.level, theme)),
        Span::raw(" ".repeat(pad)),
    ];
    if origin_w > 0 {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            truncate(&origin_text, origin_w),
            theme.dim_text(),
        ));
    }
    let mut out = vec![Line::from(spans)];
    let indent = " ".repeat((TIME + 1 + LEVEL + 1).min(w));
    for message in messages {
        out.push(Line::from(vec![
            Span::raw(indent.clone()),
            Span::styled(
                truncate(&message, message_w),
                message_style(&entry.level, theme),
            ),
        ]));
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proxyboy_core::script::Phase;

    pub fn entry(seq: u64, rule_id: &str) -> ScriptLogEntry {
        ScriptLogEntry {
            seq,
            time: 0,
            level: "log".into(),
            rule_id: rule_id.into(),
            rule_name: String::new(),
            phase: Phase::Request,
            url: "https://api.test/a".into(),
            message: format!("line {seq}"),
        }
    }

    #[test]
    fn keeps_only_its_rules_lines_and_moves_past_the_others() {
        let mut console = Console::new("mine".into());
        assert!(console.take(vec![entry(1, "mine"), entry(2, "other"), entry(3, "mine")]));
        assert_eq!(
            console.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [1, 3]
        );
        assert_eq!(console.last_seq, 3);
        // Only other scripts logged: nothing to show, but those lines are not asked for
        // again.
        assert!(!console.take(vec![entry(6, "other")]));
        assert_eq!(console.last_seq, 6);
        assert_eq!(console.entries.len(), 2);
    }

    #[test]
    fn keeps_the_newest_500_lines() {
        let mut console = Console::new("mine".into());
        console.take((1..=520).map(|seq| entry(seq, "mine")).collect());
        assert_eq!(console.entries.len(), MAX_LINES);
        assert_eq!(console.entries[0].seq, 21);
        assert_eq!(console.offset, MAX_LINES - MAX_ROWS);
    }

    #[test]
    fn a_long_message_wraps_in_full_and_scrolls_by_row() {
        let theme = Theme::dark();
        let mut console = Console::new("mine".into());
        let mut long = entry(1, "mine");
        long.message = "word ".repeat(30) + "\nlast";
        console.take(vec![long]);
        // 60 columns: 12 + 1 + 5 + 1 before the message, the origin at the right.
        let lines = console.lines(60, &theme);
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(text.len() > 2, "{text:#?}");
        assert!(text.last().unwrap().trim() == "last", "{text:#?}");
        assert!(text.iter().all(|l| width(l) <= 60), "{text:#?}");
        let words: usize = text.iter().map(|l| l.matches("word").count()).sum();
        assert_eq!(words, 30, "nothing clipped: {text:#?}");
        assert_eq!(console.body_rows(60) as usize, text.len());
        // More rows than the list shows: it scrolls a row at a time.
        console.take((2..=12).map(|seq| entry(seq, "mine")).collect());
        let total = text.len() + 11;
        assert_eq!(console.max_offset(), total - MAX_ROWS);
        assert_eq!(console.lines(60, &theme).len(), MAX_ROWS);
        console.scroll_to(false);
        console.scroll(1);
        assert_eq!(console.offset, 1);
        let first: String = console.lines(60, &theme)[0]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(first.starts_with("                   word"), "{first}");
    }

    #[test]
    fn new_lines_follow_only_at_the_end() {
        let mut console = Console::new("mine".into());
        console.take((1..=40).map(|seq| entry(seq, "mine")).collect());
        assert_eq!(console.offset, 30);
        console.take(vec![entry(41, "mine")]);
        assert_eq!(console.offset, 31, "at the end the view follows");
        console.scroll(-5);
        assert!(!console.follow);
        console.take(vec![entry(42, "mine")]);
        assert_eq!(console.offset, 26, "scrolled up the view stays");
        console.scroll(100);
        assert!(console.follow);
        console.clear();
        assert!(console.entries.is_empty());
        assert_eq!(console.last_seq, 42);
    }
}
