//! `LastFlows` of `crates/proxyboy-app/src/screens/rules/last_flows.rs` (LastFlows.tsx):
//! the right rail of a rule's screen, the last flows the rule touched. Each opens in
//! capture: a click, or Enter on the one the keyboard is on (Up, Down, `j`, `k`, `g`,
//! `G`, Home, End). The app's tooltip "Open flow #N in capture" has no hover to show on.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::FlowSummary;
use proxyboy_logic::format::format_duration;

use crate::model::frame::{FrameState, Target};
use crate::model::rules::RuleHit;
use crate::theme::Theme;
use crate::widgets::tag::{tag, tag_width};
use crate::widgets::{caption, truncate, width, wrap};

const EMPTY: &str = "none among the captured flows";

/// The note's lines at `width`, the tag after the last word when it fits there.
fn note_lines(note: &str, tag_text: &str, width_: u16) -> (Vec<String>, bool) {
    let mut lines = wrap(note, width_ as usize);
    let last = lines.last().map_or(0, |l| width(l)) as u16;
    let inline = !lines.is_empty() && last + 1 + tag_width(tag_text) <= width_;
    if !inline {
        lines.push(String::new());
    }
    (lines, inline)
}

/// The rows the rail takes: the caption, the flows (or the line saying there are none),
/// a row of air and the note.
pub fn height(flows: usize, note: &str, tag_text: &str, width_: u16) -> u16 {
    let (lines, _) = note_lines(note, tag_text, width_);
    1 + flows.max(1) as u16 + 1 + lines.len() as u16
}

/// Draws the rail; `cursor` is the flow the keyboard is on while the rail has the focus.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    f: &mut Frame,
    area: Rect,
    caption_text: &str,
    flows: &[FlowSummary],
    middle: fn(&FlowSummary) -> String,
    note: (&str, &str),
    cursor: Option<usize>,
    frame: &mut FrameState,
    theme: &Theme,
) {
    if area.width < 4 || area.height == 0 {
        return;
    }
    frame.hit.push(area, Target::Rule(RuleHit::Rail));
    let mut y = area.y;
    let row = |y: u16| Rect::new(area.x, y, area.width, 1);
    caption::draw(f, row(y), caption_text, theme);
    y += 1;
    if flows.is_empty() && y < area.bottom() {
        f.render_widget(
            Paragraph::new(Span::styled(
                truncate(EMPTY, area.width as usize),
                theme.dim_text(),
            )),
            row(y),
        );
        y += 1;
    }
    for (i, flow) in flows.iter().enumerate() {
        if y >= area.bottom() {
            return;
        }
        // `grid-cols-[40px_minmax(0,1fr)_auto]`: the number, what it was, how long.
        let id = flow.id.to_string();
        let duration = format_duration(flow.duration_ms);
        let on = cursor == Some(i);
        let id_w = 5u16.max(width(&id) as u16 + 1);
        let duration_w = width(&duration) as u16;
        let middle_w = area.width.saturating_sub(1 + id_w + 1 + duration_w + 1) as usize;
        let mut spans = vec![
            Span::styled(if on { "▸" } else { " " }, theme.focused_border()),
            Span::styled(format!("{id:<w$}", w = id_w as usize), theme.dim_text()),
            Span::styled(
                format!("{:<middle_w$} ", truncate(&middle(flow), middle_w)),
                theme.text(),
            ),
            Span::styled(duration, theme.muted_text()),
        ];
        if on {
            for span in &mut spans {
                span.style = span.style.add_modifier(Modifier::BOLD);
            }
        }
        let at = row(y);
        if on {
            f.buffer_mut().set_style(at, theme.selected_row());
        }
        f.render_widget(Paragraph::new(Line::from(spans)), at);
        frame.hit.push(at, Target::Rule(RuleHit::LastFlow(flow.id)));
        y += 1;
    }
    y += 1;
    let (sentence, tag_text) = note;
    let (lines, inline) = note_lines(sentence, tag_text, area.width);
    let count = lines.len();
    for (n, line) in lines.into_iter().enumerate() {
        if y >= area.bottom() {
            return;
        }
        let mut spans = vec![Span::styled(line.clone(), theme.muted_text())];
        if n + 1 == count {
            if inline {
                spans.push(Span::raw(" "));
            }
            spans.push(tag(tag_text, theme));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), row(y));
        y += 1;
    }
}

/// A key while the rail has the focus: None when it is not the rail's, else the flow to
/// open (Enter) or none (the cursor moved).
pub fn handle_key(
    key: &KeyEvent,
    flows: &[FlowSummary],
    cursor: &mut usize,
) -> Option<Option<u64>> {
    if flows.is_empty() {
        return None;
    }
    let last = flows.len() - 1;
    match key.code {
        KeyCode::Down | KeyCode::Char('j') => *cursor = (*cursor + 1).min(last),
        KeyCode::Up | KeyCode::Char('k') => *cursor = cursor.saturating_sub(1),
        KeyCode::Home | KeyCode::Char('g') => *cursor = 0,
        KeyCode::End | KeyCode::Char('G') => *cursor = last,
        KeyCode::Enter | KeyCode::Char(' ') => {
            return Some(flows.get((*cursor).min(last)).map(|flow| flow.id))
        }
        _ => return None,
    }
    Some(None)
}
