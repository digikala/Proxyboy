//! `TraceList` of `crates/proxyboy-app/src/screens/trace/list.rs` (TraceList.tsx): trace
//! lines and flows in one list, oldest first, in the order they happened. Only the rows
//! in view are built; the rows memo and the follow effects are `model::trace`.
//!
//! The list takes the flow table's keys, as TraceList.tsx does: ↑ and ↓ (Shift extends),
//! `j` and `k`, Ctrl+A, Delete and Backspace; Enter opens the focused flow in capture.
//! Page Up, Page Down, Space (Shift+Space up), Home and End scroll without moving the
//! selection, as the browser scrolls the grid; `^d` `^u` and `g` `G` scroll the same way
//! (PLAN.md decision 3). A click selects (Shift a range, Ctrl a row more or less), a
//! double click opens a flow, a right click (or the menu key, or Shift+F10) opens the
//! row's menu.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

use proxyboy_core::flow::FlowState;
use proxyboy_core::{FlowSummary, TraceLine};
use proxyboy_logic::format::{format_clock_local, format_duration};
use proxyboy_logic::platform::THIS_MACHINE;
use proxyboy_logic::trace_addresses::local_trace_url;
use proxyboy_logic::trace_copy::line_json;

use super::{open_flow, LIST};
use crate::model::frame::{MenuCommand, MenuEntry, MenuItem, MenuOwner};
use crate::model::table::DOUBLE_CLICK_TICKS;
use crate::model::trace::{tool_name, Reveal, TraceCommand, TraceHit, TraceRow};
use crate::model::Model;
use crate::msg::HostRequest;
use crate::theme::Theme;
use crate::views::context_menu;
use crate::widgets::level_badge::{level_color, level_name};
use crate::widgets::reveal::nearest;
use crate::widgets::tag::tag;
use crate::widgets::{truncate, width, wrap};

/// The `#` and time columns (`w-10`, `w-[100px]`), and the flow's indent under the
/// level (`pl-[50px]`).
const ID_W: usize = 5;
const TIME_W: usize = 12;
const INDENT: usize = 6;
/// The level's column (`w-10`), the method's least width (`min-w-[38px]`), the code's
/// (`w-7`).
const LEVEL_W: usize = 5;
const METHOD_W: usize = 5;
const CODE_W: usize = 3;
/// The rows the wheel moves.
const WHEEL: isize = 3;

// ---------------------------------------------------------------------------- drawing

/// Spans clipped to `room` columns, the last one cut with `…`.
fn clip(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut left = room;
    for span in spans {
        if left == 0 {
            break;
        }
        let w = width(&span.content);
        if w <= left {
            left -= w;
            out.push(span);
        } else {
            out.push(Span::styled(truncate(&span.content, left), span.style));
            left = 0;
        }
    }
    out
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans.iter().map(|s| width(&s.content)).sum()
}

/// A truncated cell shows one line, as CSS shows a message with newlines collapsed.
fn first_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `LineTag`: an outlined chip, the tag an app gave its line.
pub fn line_tag(text: &str, theme: &Theme) -> Vec<Span<'static>> {
    vec![
        Span::styled("[", theme.strong_border()),
        Span::styled(text.to_string(), theme.muted_text()),
        Span::styled("]", theme.strong_border()),
    ]
}

/// `FlowCode`: pending is an ellipsis, a failure is ERR.
pub fn flow_code(flow: &FlowSummary, theme: &Theme) -> Span<'static> {
    if flow.state == FlowState::Failed {
        return Span::styled("ERR", theme.err_text().add_modifier(Modifier::BOLD));
    }
    let text = flow.status.map_or("…".to_string(), |s| s.to_string());
    Span::styled(text, theme.status(flow.status))
}

fn pad(text: &str, w: usize) -> String {
    crate::widgets::fit(text, w)
}

/// What a line row shows between its time and its (empty) duration.
fn line_cells(line: &TraceLine, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled(
        pad(level_name(line.level), LEVEL_W),
        Style::new()
            .fg(level_color(line.level, theme))
            .add_modifier(Modifier::BOLD),
    )];
    spans.push(Span::raw(" "));
    if let Some(text) = &line.tag {
        spans.extend(line_tag(text, theme));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(first_line(&line.message), theme.text()));
    spans
}

fn flow_cells(flow: &FlowSummary, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    let muted = theme.muted_text();
    let method_w = METHOD_W.max(width(&flow.method));
    let code = flow_code(flow, theme);
    let code_text = pad(&code.content, CODE_W);
    let mut spans = vec![
        Span::raw(" ".repeat(INDENT)),
        Span::styled(pad(&flow.method, method_w), muted),
        Span::raw(" "),
        Span::styled(code_text, code.style),
        Span::raw(" "),
    ];
    let tags: Vec<Span<'static>> = flow
        .tags
        .iter()
        .flat_map(|t| [Span::raw(" "), tag(tool_name(*t), theme)])
        .collect();
    let used = spans_width(&spans) + spans_width(&tags);
    let target = format!("{}{}", flow.host, flow.path);
    let style = if flow.state == FlowState::Failed {
        theme.err_text()
    } else {
        muted
    };
    let target_room = room.saturating_sub(used).max(1);
    spans.push(Span::styled(truncate(&target, target_room), style));
    spans.extend(tags);
    spans
}

/// One row at `inner` columns: `#`, time, the middle, the duration at the right.
fn row_line(model: &Model, row: TraceRow, inner: usize, theme: &Theme) -> Line<'static> {
    let faint = theme.dim_text();
    let (time, duration) = match row {
        TraceRow::Line(id) => match model.flows.trace_lines.get(&id) {
            Some(line) => (format_clock_local(line.time), String::new()),
            None => (String::new(), String::new()),
        },
        TraceRow::Request(id) => match model.flows.by_id.get(&id) {
            Some(flow) => (
                format_clock_local(flow.started_at),
                format_duration(flow.duration_ms),
            ),
            None => (String::new(), String::new()),
        },
    };
    // `px-3.5`: a column each side; `gap-x-3` a column between.
    let room = inner.saturating_sub(2);
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(pad(&row.id().to_string(), ID_W), faint),
        Span::raw(" "),
        Span::styled(pad(&time, TIME_W), faint),
        Span::raw(" "),
    ];
    let dur_w = if duration.is_empty() {
        0
    } else {
        width(&duration) + 1
    };
    let middle_room = room.saturating_sub(ID_W + TIME_W + 2 + dur_w);
    let middle = match row {
        TraceRow::Line(id) => model
            .flows
            .trace_lines
            .get(&id)
            .map(|line| line_cells(line, theme))
            .unwrap_or_default(),
        TraceRow::Request(id) => model
            .flows
            .by_id
            .get(&id)
            .map(|flow| flow_cells(flow, middle_room, theme))
            .unwrap_or_default(),
    };
    let middle = clip(middle, middle_room);
    let gap = middle_room.saturating_sub(spans_width(&middle));
    spans.extend(middle);
    if !duration.is_empty() {
        spans.push(Span::raw(" ".repeat(gap + 1)));
        spans.push(Span::styled(duration, faint));
    }
    Line::from(clip(spans, inner))
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    // `rounded-lg border border-line bg-panel`; the grid's focus ring is the border in
    // wire.
    let has_focus = model.focus == LIST;
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(if has_focus {
            theme.focused_border()
        } else {
            theme.border()
        })
        .style(theme.panel_style());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let state = &mut model.trace;
    state.list_area = inner;
    state.height = inner.height as usize;
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let rows = state.rows().clone();
    if rows.is_empty() {
        state.offset = 0;
        empty(f, inner, model, theme);
        return;
    }
    match state.reveal.take() {
        Some(Reveal::End) => state.offset = state.max_offset(),
        Some(Reveal::Row(index)) => state.offset = nearest(state.offset, state.height, index),
        None => {}
    }
    state.offset = state.offset.min(state.max_offset());
    let offset = state.offset;
    let end = (offset + state.height).min(rows.len());
    let inner_w = inner.width as usize;
    for (i, row) in rows[offset..end].iter().enumerate() {
        let at = Rect::new(inner.x, inner.y + i as u16, inner.width, 1);
        let line = row_line(model, *row, inner_w, theme);
        // Selected `bg-select`, a line `bg-stripe`.
        let bg = if model.ui.is_selected(row.id()) {
            theme.select
        } else if row.is_line() {
            theme.stripe
        } else {
            theme.panel
        };
        f.render_widget(Paragraph::new(line).style(Style::new().bg(bg)), at);
        model.trace.hits.push((at, TraceHit::Row(row.id())));
    }
}

/// Nothing captured yet, with a line to send; or nothing that passes the filters.
fn empty(f: &mut Frame, area: Rect, model: &Model, theme: &Theme) {
    let nothing_captured = model.flows.order.is_empty() && model.flows.trace_lines.is_empty();
    // `max-w-[460px]`.
    let room = (area.width.saturating_sub(2) as usize).min(64);
    let mut lines: Vec<Line<'static>> = Vec::new();
    if nothing_captured {
        let port = model
            .app
            .status
            .as_ref()
            .map_or(9090, |status| status.engine.port);
        let text = format!(
            "Nothing captured yet. Flows appear here as they are captured, with the lines your app sends between them. Try one from {THIS_MACHINE}:"
        );
        lines.extend(
            wrap(&text, room)
                .into_iter()
                .map(|l| Line::styled(l, theme.dim_text())),
        );
        lines.push(Line::raw(""));
        let command = format!("curl -d 'checkout started' {}", local_trace_url(port));
        lines.extend(
            wrap(&command, room)
                .into_iter()
                .map(|l| Line::styled(l, theme.text())),
        );
    } else {
        lines.extend(
            wrap(
                "Nothing matches. Choose other levels or tags, or change the text.",
                room,
            )
            .into_iter()
            .map(|l| Line::styled(l, theme.dim_text())),
        );
    }
    let h = (lines.len() as u16).min(area.height);
    let top = area.y + (area.height - h) / 2;
    let lines: Vec<Line<'static>> = lines.into_iter().map(|l| l.centered()).collect();
    f.render_widget(Paragraph::new(lines), Rect::new(area.x, top, area.width, h));
}

// ----------------------------------------------------------------------------- events

pub fn handle_key(model: &mut Model, key: &KeyEvent) -> bool {
    let mods = key.modifiers;
    let shift = mods.contains(KeyModifiers::SHIFT);
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let plain = !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let page = page(model);
    match key.code {
        // ↑ and ↓ ignore every modifier but Shift.
        KeyCode::Down => move_selection(model, true, shift),
        KeyCode::Up => move_selection(model, false, shift),
        KeyCode::Char('j') if plain => move_selection(model, true, false),
        KeyCode::Char('k') if plain => move_selection(model, false, false),
        KeyCode::Char('a') if ctrl => select_all(model),
        KeyCode::Backspace | KeyCode::Delete if !ctrl => {
            let ids = model.ui.selected().to_vec();
            remove(model, ids);
        }
        KeyCode::PageDown => scroll(model, page),
        KeyCode::PageUp => scroll(model, -page),
        KeyCode::Char(' ') if plain => scroll(model, if shift { -page } else { page }),
        KeyCode::Char('d') if ctrl => scroll(model, (page / 2).max(1)),
        KeyCode::Char('u') if ctrl => scroll(model, -(page / 2).max(1)),
        KeyCode::Home => scroll_to_edge(model, false),
        KeyCode::End => scroll_to_edge(model, true),
        KeyCode::Char('g') if plain && !shift => scroll_to_edge(model, false),
        KeyCode::Char('G') if plain => scroll_to_edge(model, true),
        KeyCode::Enter if plain => {
            let Some(id) = model.ui.focused_id else {
                return false;
            };
            if !model.flows.by_id.contains_key(&id) {
                return false;
            }
            open_flow(model, id);
        }
        KeyCode::Menu => menu_by_key(model),
        KeyCode::F(10) if shift => menu_by_key(model),
        _ => return false,
    }
    true
}

/// WebKit's page step: most of the height, or all of it but a couple of rows.
fn page(model: &Model) -> isize {
    let h = model.trace.height;
    (h * 7 / 8).max(h.saturating_sub(2)).max(1) as isize
}

fn scroll(model: &mut Model, by: isize) {
    let before = model.trace.offset;
    model.trace.scroll_by(by);
    model.dirty |= model.trace.offset != before;
}

fn scroll_to_edge(model: &mut Model, end: bool) {
    let before = model.trace.offset;
    model.trace.offset = if end { model.trace.max_offset() } else { 0 };
    model.dirty |= model.trace.offset != before;
}

pub fn wheel(model: &mut Model, down: bool) {
    scroll(model, if down { WHEEL } else { -WHEEL });
}

fn move_selection(model: &mut Model, down: bool, extend: bool) {
    let rows = model.trace.rows().clone();
    if rows.is_empty() {
        return;
    }
    let next = match model.ui.focused_id.and_then(|id| model.trace.index_of(id)) {
        None => 0,
        Some(at) if down => (at + 1).min(rows.len() - 1),
        Some(at) => at.saturating_sub(1),
    };
    let id = rows[next].id();
    if model.ui.follow {
        model.dirty |= model.ui.set_follow(false);
    }
    if extend {
        let mut ids = model.ui.selected().to_vec();
        if !ids.contains(&id) {
            ids.push(id);
        }
        model.dirty |= model.ui.select(ids, Some(id));
    } else {
        model.dirty |= model.ui.select([id], Some(id));
    }
    model.trace.reveal = Some(Reveal::Row(next));
}

fn select_all(model: &mut Model) {
    let ids: Vec<u64> = model.trace.rows().iter().map(|row| row.id()).collect();
    let focused = model.ui.focused_id;
    model.dirty |= model.ui.select(ids, focused);
}

/// `removeSelected`: flows and trace lines share one id sequence, so one call removes
/// either; then nothing is selected.
pub fn remove(model: &mut Model, ids: Vec<u64>) {
    if ids.is_empty() {
        return;
    }
    model.requests.push(HostRequest::ClearFlows(Some(ids)));
    model.dirty |= model.ui.select([], None);
}

fn toggle(ids: &mut Vec<u64>, id: u64) {
    match ids.iter().position(|other| *other == id) {
        Some(at) => {
            ids.remove(at);
        }
        None => ids.push(id),
    }
}

/// `row_mouse_down`: Shift selects from the focused row, Ctrl (or Super) adds or takes
/// away the row, a plain press selects it alone and stops following; a second plain
/// press soon after on a flow opens it in capture.
pub fn row_mouse_down(model: &mut Model, id: u64, modifiers: KeyModifiers) {
    model.focus = LIST;
    model.dirty = true;
    let focused = model.ui.focused_id;
    if modifiers.contains(KeyModifiers::SHIFT) {
        if let Some(anchor) = focused {
            if let (Some(from), Some(to)) = (model.trace.index_of(anchor), model.trace.index_of(id))
            {
                let (lo, hi) = if from < to { (from, to) } else { (to, from) };
                let ids: Vec<u64> = model.trace.rows()[lo..=hi].iter().map(|r| r.id()).collect();
                model.dirty |= model.ui.select(ids, Some(anchor));
                return;
            }
        }
    }
    if modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) {
        let mut selected = model.ui.selected().to_vec();
        toggle(&mut selected, id);
        model.dirty |= model.ui.select(selected, Some(id));
        return;
    }
    if model.ui.follow {
        model.dirty |= model.ui.set_follow(false);
    }
    model.dirty |= model.ui.select([id], Some(id));
    let now = model.ticks;
    let double = matches!(model.trace.last_press,
        Some((last, at)) if last == id && now.saturating_sub(at) <= DOUBLE_CLICK_TICKS);
    model.trace.last_press = Some((id, now));
    // `onDoubleClick`: a flow opens in capture.
    if double && model.flows.by_id.contains_key(&id) {
        model.trace.last_press = None;
        open_flow(model, id);
    }
}

/// The menu of the focused row, from the keyboard, under the row.
fn menu_by_key(model: &mut Model) {
    let Some(id) = model
        .ui
        .focused_id
        .filter(|id| model.trace.index_of(*id).is_some())
    else {
        return;
    };
    let row = model
        .trace
        .hits
        .iter()
        .find(|(_, hit)| *hit == TraceHit::Row(id))
        .map(|(rect, _)| *rect);
    let list = model.trace.list_area;
    let at = match row {
        Some(row) => Position::new(row.x + 2, row.y + 1),
        None => Position::new(list.x + 2, list.y + 1),
    };
    row_context_menu(model, id, at, KeyModifiers::NONE);
}

/// `row_context_menu`: the menu for the selection when the row is in it, else for the
/// row alone, which becomes the selection. Ctrl held toggles the row first.
pub fn row_context_menu(model: &mut Model, id: u64, at: Position, modifiers: KeyModifiers) {
    model.focus = LIST;
    if modifiers.contains(KeyModifiers::CONTROL) {
        let mut selected = model.ui.selected().to_vec();
        toggle(&mut selected, id);
        model.dirty |= model.ui.select(selected, Some(id));
    }
    let mut ids = model.ui.selected().to_vec();
    if !ids.contains(&id) {
        ids = vec![id];
        model.dirty |= model.ui.select(ids.clone(), Some(id));
    }
    let item = |label: &str, command: TraceCommand| {
        MenuItem::Item(MenuEntry::new(label, MenuCommand::Trace(command)))
    };
    let mut items: Vec<MenuItem> = Vec::new();
    if let Some(line) = model.flows.trace_lines.get(&id) {
        items.push(item(
            "Copy message",
            TraceCommand::Copy {
                text: line.message.clone(),
                what: "Message",
            },
        ));
        items.push(item(
            "Copy as JSON",
            TraceCommand::Copy {
                text: line_json(line),
                what: "Trace line",
            },
        ));
    } else if let Some(flow) = model.flows.by_id.get(&id) {
        items.push(item(
            "Copy URL",
            TraceCommand::Copy {
                text: flow.url.clone(),
                what: "URL",
            },
        ));
        items.push(MenuItem::Item(
            MenuEntry::new(
                "Open in capture",
                MenuCommand::Trace(TraceCommand::OpenFlow(id)),
            )
            .hint("Enter"),
        ));
    } else {
        return;
    }
    items.push(MenuItem::Separator);
    let label = if ids.len() > 1 {
        format!("Delete {} rows", ids.len())
    } else {
        "Delete".to_string()
    };
    items.push(MenuItem::Item(
        MenuEntry::new(label, MenuCommand::Trace(TraceCommand::Delete(ids)))
            .hint("⌫")
            .danger(),
    ));
    context_menu::open(model, MenuOwner::TraceRow, at, items);
}
