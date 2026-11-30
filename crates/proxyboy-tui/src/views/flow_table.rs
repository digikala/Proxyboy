//! `FlowTable` of `crates/proxyboy-app/src/views/flow_table.rs` (FlowTable.tsx): the
//! flows that pass the filters, one row each, only the rows in view drawn. Sortable by
//! any column (a click on its header), columns resizable (drag the edge after a header,
//! a double click resets it) and three of them optional (right-click the header), with
//! multi-selection by Shift and Ctrl, the follow effect, rows a rule changed marked in
//! the rule's colour, a menu on each row (right click, the menu key or Shift+F10), and
//! the table's keys.
//!
//! As in the app, each column's header and the edge after it are tab stops before the
//! grid: Enter or Space on a header sorts by it, Left and Right on an edge resize its
//! column (Shift for ten), and the menu key or Shift+F10 on either opens the menu of
//! columns. The header's and the edge's tooltips show in the status bar while they have
//! the focus (`hint`); a header tabbed to off the side scrolls into view.
//!
//! What the table keeps is `model::table`; this is the drawing and the input. Space and
//! Delete are the action table's (`actions.rs`, `Context::FlowTable`); the rest of the
//! app's keys are here: ↑ ↓ (Shift extends), Ctrl+A, and decision 3's `j k g G ^d ^u`
//! with Home, End, PageUp and PageDown. ← → scroll sideways when the chosen columns are
//! wider than the table, as the browser's arrows scroll the app's grid.
//!
//! No hover in a terminal (D5), so no tooltips: a cell's exact value is the
//! inspector's. Opacity tints are mixed into the background where the theme is true
//! colour, and dropped where it was mapped to 256 colours.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Alignment, Constraint, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};
use ratatui::Frame;

use proxyboy_core::flow::{FlowDetail, FlowState, FlowTag};
use proxyboy_core::rules::matcher::{MatchMode, Matcher};
use proxyboy_core::FlowSummary;
use proxyboy_logic::diff_parts::ComparePart;
use proxyboy_logic::drafts::{new_mock_rule, new_redirect_rule, new_script_rule};
use proxyboy_logic::filters::short_type;
use proxyboy_logic::format::{
    format_bytes, format_clock_local, format_duration, new_id, to_curl, to_http_message,
};

use super::context_menu;
use super::focused;
use super::frame::{breakpoint, Breakpoint};
use crate::model::frame::{MenuCommand, MenuEntry, MenuItem, MenuOwner, Target};
use crate::model::table::{
    clamp_width, tool_name, Column, ColumnKey, DetailFor, FlowCommand, FlowVerb, Resizing, Reveal,
    BAR, COLUMNS, COLUMN_GAP, DOUBLE_CLICK_TICKS,
};
use crate::model::ui::{RuleToolView, ToolDraft, ToolTarget};
use crate::model::{Focus, Model};
use crate::msg::HostRequest;
use crate::theme::Theme;
use crate::widgets::{is_activate, truncate, width, wrap};

/// Rows a turn of the wheel moves.
const WHEEL_ROWS: isize = 3;

// ---------------------------------------------------------------------------- drawing

/// A column as drawn: where it starts on screen and how wide it is.
#[derive(Clone, Copy)]
struct Drawn {
    column: &'static Column,
    x: u16,
    width: u16,
}

/// The columns that fit in `area`, from the first one scrolled to.
fn drawn_columns(model: &mut Model, area: Rect) -> Vec<Drawn> {
    let full = breakpoint(model.size.0) == Breakpoint::Wide;
    let layout = &model.table.layout;
    let columns = layout.visible(full);
    let min = layout.min_width(&columns);
    let widths = layout.track_widths(&columns, area.width.max(min));
    let mut first = if min <= area.width {
        0
    } else {
        model
            .table
            .first_column
            .min(columns.len().saturating_sub(1))
    };
    let lay_out = |first: usize| {
        let mut drawn = Vec::new();
        let mut x = BAR;
        for (column, &w) in columns.iter().zip(&widths).skip(first) {
            let start = x + COLUMN_GAP;
            // A sliver of a column would be `…` alone on every row: the room stays blank.
            if area.width.saturating_sub(start) < w.min(3) {
                break;
            }
            let w = w.min(area.width - start);
            drawn.push(Drawn {
                column,
                x: area.x + start,
                width: w,
            });
            x = start + w;
        }
        drawn
    };
    // A header or an edge with the focus is scrolled into view, as the browser does.
    let focused = match model.focus {
        Focus::FlowHeader(key) | Focus::FlowEdge(key) => columns.iter().position(|c| c.key == key),
        _ => None,
    };
    let mut drawn = lay_out(first);
    if let Some(at) = focused {
        if at < first {
            first = at;
            drawn = lay_out(first);
        }
        while first < at && !drawn.iter().any(|d| d.column.key == columns[at].key) {
            first += 1;
            drawn = lay_out(first);
        }
    }
    model.table.first_column = first;
    drawn
}

/// The header's tab stops, in the app's order: each column's button, then its edge.
pub fn header_stops(model: &Model) -> Vec<Focus> {
    let full = breakpoint(model.size.0) == Breakpoint::Wide;
    model
        .table
        .layout
        .visible(full)
        .iter()
        .flat_map(|c| [Focus::FlowHeader(c.key), Focus::FlowEdge(c.key)])
        .collect()
}

/// What the app's tooltips say about a header or an edge with the focus.
pub fn hint(model: &Model) -> Option<&'static str> {
    match model.focus {
        Focus::FlowHeader(_) => Some("Right-click to choose the columns"),
        Focus::FlowEdge(_) => Some("Drag to resize, double-click to reset"),
        _ => None,
    }
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    model.frame.hit.push(area, Target::Region(Focus::Flows));
    // Up to date with what arrived since the last message (the tests draw a model no
    // message has run through).
    let _ = model
        .table
        .refresh(&model.flows, &mut model.ui, &mut model.visible);
    let drawn = drawn_columns(model, area);
    model.table.drawn = drawn.iter().map(|d| (d.column.key, d.x, d.width)).collect();

    let body_height = area.height.saturating_sub(1) as usize;
    model.table.settle_offset(body_height);
    let rows = model.table.rows().clone();
    let start = model.table.offset;
    let end = (start + body_height).min(rows.len());

    let has_focus = model.focus == Focus::Flows;
    let header = header_row(model, &drawn, has_focus, theme);
    let body: Vec<Row> = rows[start..end]
        .iter()
        .filter_map(|id| model.flows.by_id.get(id))
        .map(|flow| flow_row(flow, model.ui.is_selected(flow.id), &drawn, theme))
        .collect();
    let mut widths = vec![Constraint::Length(BAR)];
    widths.extend(drawn.iter().map(|d| Constraint::Length(d.width)));
    let table = Table::new(body, widths)
        .header(header)
        .column_spacing(COLUMN_GAP)
        .style(Style::new().fg(theme.muted).bg(theme.bg));
    f.render_widget(table, area);

    // Header cells, then the edges after them, then the rows: the last drawn wins a click.
    for d in &drawn {
        let cell = Rect::new(d.x, area.y, d.width, 1);
        model.frame.hit.push(cell, Target::FlowHeader(d.column.key));
    }
    for d in &drawn {
        let edge = d.x + d.width;
        if edge < area.right() {
            let rect = Rect::new(edge, area.y, 1, 1);
            model.frame.hit.push(rect, Target::FlowEdge(d.column.key));
            // The edge with the focus is lit (`focus-visible: bg wire/50`).
            if model.focus == Focus::FlowEdge(d.column.key) {
                f.render_widget(
                    Paragraph::new("│").style(Style::new().fg(theme.wire).bg(theme.bg)),
                    rect,
                );
            }
        }
    }
    for (i, id) in rows[start..end].iter().enumerate() {
        let row = Rect::new(area.x, area.y + 1 + i as u16, area.width, 1);
        model.frame.hit.push(row, Target::FlowRow(*id));
    }

    if rows.is_empty() && body_height > 0 {
        let body = Rect::new(area.x, area.y + 1, area.width, body_height as u16);
        empty(f, body, model, theme);
    }
}

fn header_row(model: &Model, drawn: &[Drawn], has_focus: bool, theme: &Theme) -> Row<'static> {
    let sort = model.table.sort;
    // The grid's focus ring (`focus-visible`, wire): the marker every region shows.
    let marker = if has_focus { "▸" } else { " " };
    let mut cells = vec![Cell::from(Span::styled(
        marker,
        Style::new().fg(theme.wire),
    ))];
    for d in drawn {
        let key = d.column.key;
        let sorted = sort.key == key;
        let chevron = match (sorted, key == ColumnKey::Id, sort.ascending) {
            (true, false, true) => Some("▲"),
            (true, _, false) => Some("▾"),
            _ => None,
        };
        let w = d.width as usize;
        let label = d.column.label.to_uppercase();
        let text = match chevron {
            Some(chevron) if w >= 3 => format!("{} {chevron}", truncate(&label, w - 2)),
            _ => truncate(&label, w),
        };
        let style = if sorted {
            Style::new().fg(theme.muted)
        } else {
            Style::new().fg(theme.faint)
        };
        let style = if model.focus == Focus::FlowHeader(key) {
            focused(style, theme)
        } else {
            style
        };
        cells.push(Cell::from(aligned(text, w, d.column.right).style(style)));
    }
    Row::new(cells)
}

/// A line of `text` in `w` columns, pushed right for the number columns.
fn aligned(text: String, w: usize, right: bool) -> Line<'static> {
    let text = truncate(&text, w);
    if right {
        let pad = w.saturating_sub(width(&text));
        Line::from(format!("{}{text}", " ".repeat(pad)))
    } else {
        Line::from(text)
    }
}

/// `color` at `alpha` over `under`, as the CSS's `color / 8%` paints it. Only true
/// colour can be mixed; on 256 colours the tint is left out.
fn mix(color: Color, under: Color, alpha: f32) -> Option<Color> {
    match (color, under) {
        (Color::Rgb(r, g, b), Color::Rgb(ur, ug, ub)) => {
            let m =
                |c: u8, u: u8| (f32::from(c) * alpha + f32::from(u) * (1. - alpha)).round() as u8;
            Some(Color::Rgb(m(r, ur), m(g, ug), m(b, ub)))
        }
        _ => None,
    }
}

/// The rule a row is marked for: the first that changed the flow.
fn marking_tag(flow: &FlowSummary, theme: &Theme) -> Option<FlowTag> {
    flow.tags
        .iter()
        .copied()
        .find(|tag| theme.tag_color(*tag).is_some())
}

/// One row (`FlowRow`). A flow a rule changed is marked in the colour of that rule's
/// kind: a bar at the left and a tint, and the Rule chip takes it. A selected row keeps
/// the bar but not the tint: selection has to read the same on every row.
fn flow_row(flow: &FlowSummary, selected: bool, drawn: &[Drawn], theme: &Theme) -> Row<'static> {
    let rule = marking_tag(flow, theme).and_then(|tag| theme.tag_color(tag));
    let row_bg = match (selected, rule) {
        (true, _) => theme.select,
        (false, Some(rule)) => mix(rule, theme.bg, 0.08).unwrap_or(theme.bg),
        (false, None) => theme.bg,
    };
    let bar = match rule {
        Some(rule) => Span::styled("┃", Style::new().fg(rule)),
        None => Span::raw(" "),
    };
    let mut cells = vec![Cell::from(bar)];
    for d in drawn {
        let line = cell(d.column, flow, d.width as usize, rule, row_bg, theme);
        cells.push(Cell::from(line));
    }
    Row::new(cells).style(Style::new().bg(row_bg))
}

/// A cell's content in `w` columns: never wider, clipped with `…`.
fn cell(
    column: &Column,
    flow: &FlowSummary,
    w: usize,
    rule: Option<Color>,
    row_bg: Color,
    theme: &Theme,
) -> Line<'static> {
    let plain = |value: &str| Line::from(truncate(value, w));
    let right = |value: String| aligned(value, w, true);
    match column.key {
        ColumnKey::Id => plain(&flow.id.to_string()).style(Style::new().fg(theme.faint)),
        ColumnKey::Rule => rule_chip(flow, w, rule, row_bg, theme),
        ColumnKey::Method => plain(&flow.method),
        ColumnKey::Status => {
            if flow.state == FlowState::Failed {
                return plain("ERR").style(theme.err_text().add_modifier(Modifier::BOLD));
            }
            let text = flow.status.map_or("…".to_string(), |s| s.to_string());
            plain(&text).style(theme.status(flow.status))
        }
        ColumnKey::Host => plain(&flow.host),
        ColumnKey::Path => {
            let color = if flow.state == FlowState::Failed {
                theme.err
            } else {
                theme.fg
            };
            plain(&flow.path).style(Style::new().fg(color))
        }
        ColumnKey::Client => plain(&flow.client),
        ColumnKey::Type => plain(&short_type(flow)),
        ColumnKey::RequestSize => right(if flow.request_size > 0 {
            format_bytes(Some(flow.request_size))
        } else {
            String::new()
        }),
        ColumnKey::ResponseSize => right(format_bytes(flow.response_size)),
        ColumnKey::DurationMs => right(format_duration(flow.duration_ms)),
        ColumnKey::StartedAt => plain(&format_clock_local(flow.started_at)),
    }
}

/// The Rule cell: a chip with the first tool that touched the flow, in the row's rule
/// colour (plain outside a marked row), then `+N` for the others.
fn rule_chip(
    flow: &FlowSummary,
    w: usize,
    rule: Option<Color>,
    row_bg: Color,
    theme: &Theme,
) -> Line<'static> {
    // The rule the row is marked for comes first, so the chip's name and colour agree.
    let marking = marking_tag(flow, theme);
    let mut tags = flow.tags.clone();
    tags.sort_by_key(|tag| Some(*tag) != marking);
    let Some(first) = tags.first() else {
        return Line::default();
    };
    let color = rule.unwrap_or(theme.muted);
    let chip_bg = mix(color, row_bg, 0.14).unwrap_or(row_bg);
    let chip = truncate(&format!(" {} ", tool_name(*first)), w);
    let room = w.saturating_sub(width(&chip));
    let mut spans = vec![Span::styled(
        chip,
        Style::new()
            .fg(color)
            .bg(chip_bg)
            .add_modifier(Modifier::BOLD),
    )];
    if tags.len() > 1 {
        let more = format!(" +{}", tags.len() - 1);
        if width(&more) <= room {
            spans.push(Span::styled(more, Style::new().fg(theme.faint)));
        }
    }
    Line::from(spans)
}

/// `EmptyState` of the table: nothing captured, or nothing that passes the filters.
fn empty(f: &mut Frame, area: Rect, model: &Model, theme: &Theme) {
    if area.width < 3 {
        return;
    }
    let nothing_captured = model.flows.order.is_empty();
    let address = model
        .app
        .status
        .as_ref()
        .map(|status| {
            let ip = status
                .engine
                .addresses
                .first()
                .cloned()
                .unwrap_or_else(|| "127.0.0.1".into());
            format!("{ip}:{}", status.engine.port)
        })
        .unwrap_or_default();
    let text = if nothing_captured {
        format!("Nothing captured yet. Point a device at {address}, or type connect.")
    } else {
        "No flow matches. Pick another source, or relax the filters.".to_string()
    };
    // `p-6`: a column of air each side.
    let inner = Rect::new(area.x + 1, area.y, area.width - 2, area.height);
    let room = inner.width as usize;
    let mut lines = wrap(&text, room);
    lines.truncate(inner.height as usize);
    // The address and the verb are set apart (`font-mono text-muted`).
    let marked: Vec<&str> = if nothing_captured {
        [address.as_str(), "connect"]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let lines: Vec<Line> = lines
        .into_iter()
        .map(|line| styled_runs(&truncate(&line, room), &marked, theme))
        .collect();
    let count = lines.len() as u16;
    let top = inner.y + (inner.height - count) / 2;
    let paragraph = Paragraph::new(lines)
        .style(theme.dim_text())
        .alignment(Alignment::Center);
    f.render_widget(paragraph, Rect::new(inner.x, top, inner.width, count));
}

/// A line with every run in `marked` muted and the rest faint.
fn styled_runs(line: &str, marked: &[&str], theme: &Theme) -> Line<'static> {
    let mut spans = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let next = marked
            .iter()
            .filter_map(|m| rest.find(m).map(|at| (at, m.len())))
            .min();
        match next {
            Some((at, len)) => {
                if at > 0 {
                    spans.push(Span::raw(rest[..at].to_string()));
                }
                spans.push(Span::styled(
                    rest[at..at + len].to_string(),
                    theme.muted_text(),
                ));
                rest = &rest[at + len..];
            }
            None => {
                spans.push(Span::raw(rest.to_string()));
                break;
            }
        }
    }
    Line::from(spans)
}

// ----------------------------------------------------------------------------- input

enum Step {
    By(isize),
    To(usize),
}

/// The table's own keys while it has the focus. False for a key it leaves to the
/// action table (Space, Delete, Esc, Tab …).
pub fn handle_key(model: &mut Model, key: &KeyEvent) -> bool {
    let mods = key.modifiers;
    let shift = mods.contains(KeyModifiers::SHIFT);
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let plain = !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let page = model.table.height.max(1) as isize;
    let last = model.table.rows().len().saturating_sub(1);
    match key.code {
        // ↑ and ↓ ignore every modifier but Shift.
        KeyCode::Down => move_selection(model, Step::By(1), shift),
        KeyCode::Up => move_selection(model, Step::By(-1), shift),
        KeyCode::Char('j') if plain => move_selection(model, Step::By(1), false),
        KeyCode::Char('k') if plain => move_selection(model, Step::By(-1), false),
        KeyCode::Char('a') if ctrl => select_all(model),
        KeyCode::PageDown => move_selection(model, Step::By(page), false),
        KeyCode::PageUp => move_selection(model, Step::By(-page), false),
        KeyCode::Char('d') if ctrl => move_selection(model, Step::By((page / 2).max(1)), false),
        KeyCode::Char('u') if ctrl => move_selection(model, Step::By(-(page / 2).max(1)), false),
        KeyCode::Home => move_selection(model, Step::To(0), false),
        KeyCode::End => move_selection(model, Step::To(last), false),
        KeyCode::Char('g') if plain && !shift => move_selection(model, Step::To(0), false),
        KeyCode::Char('G') if plain => move_selection(model, Step::To(last), false),
        KeyCode::Left if mods.is_empty() => sideways(model, -1),
        KeyCode::Right if mods.is_empty() => sideways(model, 1),
        KeyCode::Menu => menu_by_key(model),
        KeyCode::F(10) if shift => menu_by_key(model),
        _ => return false,
    }
    true
}

/// A column's header or edge with the focus. The header is a button: Enter or Space
/// sorts by it. The edge moves with Left and Right, ten at a time with Shift. On either,
/// the menu key or Shift+F10 opens the menu of columns the header's right click opens.
/// False for a key they leave to the window.
pub fn handle_header_key(model: &mut Model, key: &KeyEvent) -> bool {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let menu = key.code == KeyCode::Menu || (key.code == KeyCode::F(10) && shift);
    match model.focus {
        _ if menu => {
            let at = match model.focus {
                Focus::FlowHeader(k) => model.frame.hit.rect(Target::FlowHeader(k)),
                Focus::FlowEdge(k) => model.frame.hit.rect(Target::FlowEdge(k)),
                _ => None,
            }
            .or_else(|| model.frame.hit.rect(Target::Region(Focus::Flows)))
            .map_or(Position::new(0, 1), |r| Position::new(r.x, r.y + 1));
            open_column_menu(model, at);
        }
        Focus::FlowHeader(column) if plain && is_activate(key) => {
            model.table.toggle_sort(column);
            model.dirty = true;
        }
        Focus::FlowEdge(column) if plain && matches!(key.code, KeyCode::Left | KeyCode::Right) => {
            let step: i32 = if key.code == KeyCode::Right { 1 } else { -1 };
            let step = if shift { step * 10 } else { step };
            let width = clamp_width(i32::from(track_width(model, column)) + step);
            if model.table.set_width(column, width) {
                model.table.save_widths(&mut model.prefs);
                model.dirty = true;
            }
        }
        _ => return false,
    }
    true
}

/// A column's width as the table lays it out now: a flowing column has none stored.
fn track_width(model: &Model, key: ColumnKey) -> u16 {
    let full = breakpoint(model.size.0) == Breakpoint::Wide;
    let layout = &model.table.layout;
    let columns = layout.visible(full);
    let min = layout.min_width(&columns);
    let room = model
        .frame
        .hit
        .rect(Target::Region(Focus::Flows))
        .map_or(model.size.0, |r| r.width);
    let widths = layout.track_widths(&columns, room.max(min));
    columns
        .iter()
        .zip(widths)
        .find(|(c, _)| c.key == key)
        .map_or(0, |(_, w)| w)
}

/// `move_selection`: the next or previous row (or a page, or an end), adding it to the
/// selection when extending.
fn move_selection(model: &mut Model, step: Step, extend: bool) {
    let rows = model.table.rows().clone();
    if rows.is_empty() {
        return;
    }
    let current = model.ui.focused_id.and_then(|id| model.table.index_of(id));
    let next = match (current, step) {
        (_, Step::To(at)) => at.min(rows.len() - 1),
        (None, Step::By(_)) => 0,
        (Some(at), Step::By(by)) => at.saturating_add_signed(by).min(rows.len() - 1),
    };
    let id = rows[next];
    if extend {
        let mut ids = model.ui.selected().to_vec();
        if !ids.contains(&id) {
            ids.push(id);
        }
        model.dirty |= model.ui.select(ids, Some(id));
    } else {
        model.dirty |= model.ui.select([id], Some(id));
    }
    model.table.reveal = Some(Reveal::Row(next));
}

fn select_all(model: &mut Model) {
    let rows = model.table.rows().to_vec();
    let focused = model.ui.focused_id;
    model.dirty |= model.ui.select(rows, focused);
}

/// One column sideways, when the chosen columns do not fit.
fn sideways(model: &mut Model, by: isize) {
    let table = &mut model.table;
    let next = table.first_column.saturating_add_signed(by);
    if next != table.first_column {
        table.first_column = next;
        model.dirty = true;
    }
}

/// The menu of the focused row, from the keyboard, under the row.
fn menu_by_key(model: &mut Model) {
    let id = model
        .ui
        .focused_id
        .filter(|id| model.table.index_of(*id).is_some())
        .or_else(|| model.ui.selected().first().copied());
    let Some(id) = id else {
        return;
    };
    let table = model.frame.hit.rect(Target::Region(Focus::Flows));
    let at = match model.frame.hit.rect(Target::FlowRow(id)) {
        Some(row) => Position::new(row.x + 2, row.y + 1),
        None => table.map_or(Position::new(0, 0), |t| Position::new(t.x + 2, t.y + 1)),
    };
    open_row_menu(model, id, at, false);
}

/// Whether the pointer is on the table and nothing drawn over it.
fn on_table(target: Option<Target>) -> bool {
    matches!(
        target,
        Some(
            Target::Region(Focus::Flows)
                | Target::FlowHeader(_)
                | Target::FlowEdge(_)
                | Target::FlowRow(_)
        )
    )
}

/// The mouse on the table. True when the event was the table's.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    let target = model.frame.hit.at(at);
    match mouse.kind {
        MouseEventKind::Drag(MouseButton::Left) => {
            let Some(resizing) = model.table.resizing else {
                return false;
            };
            let width =
                i32::from(resizing.from) + i32::from(mouse.column) - i32::from(resizing.start_x);
            model.dirty |= model.table.set_width(resizing.key, clamp_width(width));
            true
        }
        MouseEventKind::Up(MouseButton::Left) => {
            if model.table.resizing.take().is_none() {
                return false;
            }
            model.table.save_widths(&mut model.prefs);
            model.dirty = true;
            true
        }
        MouseEventKind::Down(MouseButton::Left) => match target {
            Some(Target::FlowEdge(key)) => {
                press_edge(model, key, mouse.column);
                true
            }
            // A click does not take the focus (WebKit's buttons).
            Some(Target::FlowHeader(key)) => {
                model.table.toggle_sort(key);
                model.dirty = true;
                true
            }
            Some(Target::FlowRow(id)) => {
                model.focus = Focus::Flows;
                row_mouse_down(model, id, mouse.modifiers);
                true
            }
            _ => false,
        },
        MouseEventKind::Down(MouseButton::Right) => match target {
            Some(Target::FlowHeader(_) | Target::FlowEdge(_)) => {
                open_column_menu(model, at);
                true
            }
            Some(Target::FlowRow(id)) => {
                model.focus = Focus::Flows;
                let ctrl = mouse.modifiers.contains(KeyModifiers::CONTROL);
                open_row_menu(model, id, at, ctrl);
                true
            }
            Some(Target::Region(Focus::Flows)) => {
                model.focus = Focus::Flows;
                model.dirty = true;
                true
            }
            _ => false,
        },
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if on_table(target) => {
            let by = if mouse.kind == MouseEventKind::ScrollDown {
                WHEEL_ROWS
            } else {
                -WHEEL_ROWS
            };
            let before = model.table.offset;
            model.table.scroll_by(by);
            model.dirty |= model.table.offset != before;
            true
        }
        MouseEventKind::ScrollRight | MouseEventKind::ScrollLeft if on_table(target) => {
            sideways(
                model,
                if mouse.kind == MouseEventKind::ScrollRight {
                    1
                } else {
                    -1
                },
            );
            true
        }
        _ => false,
    }
}

/// A press on a column's edge: a drag starts; a second press soon after resets it.
fn press_edge(model: &mut Model, key: ColumnKey, x: u16) {
    let now = model.ticks;
    let double = matches!(model.table.edge_press,
        Some((last, at)) if last == key && now.saturating_sub(at) <= DOUBLE_CLICK_TICKS);
    if double {
        model.table.edge_press = None;
        model.table.resizing = None;
        model.table.reset_width(key, &mut model.prefs);
        model.dirty = true;
        return;
    }
    model.table.edge_press = Some((key, now));
    // A flowing column has no width stored: it starts from what is drawn.
    let from = model
        .table
        .drawn
        .iter()
        .find(|(k, ..)| *k == key)
        .map_or(0, |(_, _, w)| *w);
    model.table.resizing = Some(Resizing {
        key,
        from,
        start_x: x,
    });
}

/// `row_mouse_down`: Shift selects the range from the focused row, Ctrl (or Super)
/// toggles the row, a plain click selects it alone and stops following.
fn row_mouse_down(model: &mut Model, id: u64, modifiers: KeyModifiers) {
    let focused = model.ui.focused_id;
    if modifiers.contains(KeyModifiers::SHIFT) {
        if let Some(anchor) = focused {
            if let (Some(from), Some(to)) = (model.table.index_of(anchor), model.table.index_of(id))
            {
                let (lo, hi) = if from < to { (from, to) } else { (to, from) };
                let ids = model.table.rows()[lo..=hi].to_vec();
                model.dirty |= model.ui.select(ids, Some(anchor));
                return;
            }
        }
    }
    if modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) {
        toggle_row(model, id);
        return;
    }
    if model.ui.follow {
        model.dirty |= model.ui.set_follow(false);
    }
    model.dirty |= model.ui.select([id], Some(id));
}

fn toggle_row(model: &mut Model, id: u64) {
    let mut selected = model.ui.selected().to_vec();
    match selected.iter().position(|other| *other == id) {
        Some(at) => {
            selected.remove(at);
        }
        None => selected.push(id),
    }
    model.dirty |= model.ui.select(selected, Some(id));
}

/// `row_context_menu`: the menu for the selection when the row is in it, else for the
/// row alone (which becomes the selection). Ctrl held toggles the row first, as the web
/// view saw a Ctrl-click.
fn open_row_menu(model: &mut Model, id: u64, at: Position, ctrl: bool) {
    let Some(flow) = model.flows.by_id.get(&id).cloned() else {
        return;
    };
    if ctrl {
        toggle_row(model, id);
    }
    let mut ids = model.ui.selected().to_vec();
    if !ids.contains(&id) {
        ids = vec![id];
        model.dirty |= model.ui.select(ids.clone(), Some(id));
    }
    let pinned = model.ui.pinned_hosts.contains(&flow.host);
    let item = |label: &str, command: FlowCommand| {
        MenuEntry::new(label.to_string(), MenuCommand::Flow(command))
    };
    let mut items: Vec<MenuItem> = vec![
        MenuItem::Item(item("Copy URL", FlowCommand::CopyUrl(flow.url.clone()))),
        MenuItem::Item(item("Copy as cURL", FlowCommand::CopyCurl(id))),
        MenuItem::Item(
            item("Copy response body", FlowCommand::CopyResponseBody(id))
                .disabled(flow.state != FlowState::Completed),
        ),
    ];
    // A diff needs exactly two flows, so the entries only appear then.
    if let [a, b] = ids[..] {
        items.push(MenuItem::Separator);
        for (label, part) in [
            ("Diff answers", ComparePart::Response),
            ("Diff requests", ComparePart::Request),
        ] {
            items.push(MenuItem::Item(item(label, FlowCommand::Diff([a, b], part))));
        }
    }
    items.push(MenuItem::Separator);
    for (label, verb) in [
        ("Mock this answer…", FlowVerb::Mock),
        ("Redirect this host…", FlowVerb::Redirect),
        ("Change with a script…", FlowVerb::Script),
    ] {
        items.push(MenuItem::Item(item(label, FlowCommand::Verb(verb, id))));
    }
    items.push(MenuItem::Separator);
    let host = flow.host.clone();
    let pin = if pinned {
        format!("Unpin {host}")
    } else {
        format!("Pin {host}")
    };
    items.push(MenuItem::Item(item(&pin, FlowCommand::TogglePin(host))));
    let delete = if ids.len() > 1 {
        format!("Delete {} flows", ids.len())
    } else {
        "Delete".to_string()
    };
    items.push(MenuItem::Item(
        item(&delete, FlowCommand::Delete(ids)).danger(),
    ));
    context_menu::open(model, MenuOwner::FlowRow, at, items);
}

/// `open_column_menu`: the optional columns, each with a tick while shown.
fn open_column_menu(model: &mut Model, at: Position) {
    let items = COLUMNS
        .iter()
        .filter_map(|c| {
            let name = c.optional?;
            let entry = MenuEntry::new(name, MenuCommand::Flow(FlowCommand::ToggleColumn(c.key)))
                .checked(model.table.layout.shown.contains(&c.key));
            Some(MenuItem::Item(entry))
        })
        .collect();
    context_menu::open(model, MenuOwner::FlowColumns, at, items);
}

// -------------------------------------------------------------------------- commands

/// What an item of the table's menus does, once the menu has closed.
pub fn run_command(model: &mut Model, command: FlowCommand) {
    match command {
        FlowCommand::CopyUrl(url) => copy(model, &url, "URL"),
        FlowCommand::CopyCurl(id) => wait_for(model, id, DetailFor::Curl),
        FlowCommand::CopyResponseBody(id) => wait_for(model, id, DetailFor::ResponseBody),
        FlowCommand::Diff(ids, part) => model.diff_flows(ids, part),
        FlowCommand::Verb(FlowVerb::Mock, id) => wait_for(model, id, DetailFor::Mock),
        FlowCommand::Verb(verb, id) => {
            if let Some(flow) = model.flows.by_id.get(&id).cloned() {
                run_flow_verb(model, verb, &flow, None);
            }
        }
        FlowCommand::TogglePin(host) => {
            model.dirty |= model.ui.toggle_pinned(&host, &mut model.prefs);
        }
        FlowCommand::Delete(ids) => remove_flows(model, ids),
        FlowCommand::ToggleColumn(key) => {
            model.table.toggle_column(key, &mut model.prefs);
            model.dirty = true;
        }
    }
}

/// `remove_flows`: nothing to do without ids; otherwise the flows go and so does the
/// selection.
pub fn remove_flows(model: &mut Model, ids: Vec<u64>) {
    if ids.is_empty() {
        return;
    }
    model.requests.push(HostRequest::ClearFlows(Some(ids)));
    model.dirty |= model.ui.select([], None);
}

/// Asks the host for a flow's detail; `detail_arrived` finishes the job.
fn wait_for(model: &mut Model, id: u64, why: DetailFor) {
    model.table.waiting.push((id, why));
    model.requests.push(HostRequest::GetFlow(id));
}

/// The host's answer to `getFlow`, for what the table's menu waits for.
pub fn detail_arrived(model: &mut Model, id: u64, detail: Option<&FlowDetail>) {
    let mut whys = Vec::new();
    model.table.waiting.retain(|(waiting, why)| {
        let mine = *waiting == id;
        if mine {
            whys.push(*why);
        }
        !mine
    });
    for why in whys {
        match why {
            DetailFor::Curl => {
                if let Some(detail) = detail {
                    copy(model, &to_curl(detail), "cURL command");
                }
            }
            DetailFor::ResponseBody => {
                if let Some(detail) = detail {
                    let text = detail
                        .response_body
                        .as_ref()
                        .and_then(|body| body.text.clone())
                        .unwrap_or_default();
                    copy(model, &text, "Response body");
                }
            }
            DetailFor::Mock => {
                let flow = model
                    .flows
                    .by_id
                    .get(&id)
                    .cloned()
                    .or_else(|| detail.map(|d| d.summary.clone()));
                if let Some(flow) = flow {
                    run_flow_verb(model, FlowVerb::Mock, &flow, detail);
                }
            }
        }
    }
}

/// Puts `text` on the clipboard: "URL copied", "cURL command copied" …
fn copy(model: &mut Model, text: &str, what: &str) {
    // The tests do not touch the machine's clipboard.
    let result = if cfg!(test) {
        Ok(())
    } else {
        crate::widgets::clipboard::copy(text)
    };
    match result {
        Ok(()) => model.toast(format!("{what} copied")),
        Err(error) => model.toast(error),
    }
}

/// `matcher_for` of the app's commands.rs: the flow's own URL (scheme, host and path)
/// for its method.
pub fn matcher_for(flow: &FlowSummary) -> Matcher {
    let pathname = flow.path.split('?').next().unwrap_or("");
    Matcher {
        // Trailing * so the rule keeps matching when query parameters change.
        url: format!("{}://{}{}*", flow.scheme, flow.host, pathname),
        method: flow.method.clone(),
        mode: MatchMode::Wildcard,
        include_subpaths: false,
    }
}

/// `run_flow_verb` of the app's commands.rs for the verbs of the row menu: a new rule
/// from the flow, opened on its tool's screen and not saved yet. The mock takes the
/// flow's answer from `detail`. WP10 moves this to commands.rs with the Alt keys.
pub fn run_flow_verb(
    model: &mut Model,
    verb: FlowVerb,
    flow: &FlowSummary,
    detail: Option<&FlowDetail>,
) {
    let (tool, draft) = match verb {
        FlowVerb::Mock => {
            // No name: the screen then titles the rule by what it matches.
            let mut rule = new_mock_rule(new_id());
            rule.matcher = matcher_for(flow);
            let content = match detail {
                Some(detail) if detail.summary.status.is_some() => to_http_message(detail),
                _ => "HTTP/1.1 200 OK\ncontent-type: application/json\n\n{}\n".to_string(),
            };
            (RuleToolView::Mock, ToolDraft::Mock { rule, content })
        }
        FlowVerb::Redirect => {
            let mut rule = new_redirect_rule(new_id());
            rule.matcher = matcher_for(flow);
            rule.to_scheme = flow.scheme.clone();
            (RuleToolView::Redirect, ToolDraft::Redirect { rule })
        }
        FlowVerb::Script => {
            let mut rule = new_script_rule(new_id());
            rule.matcher = matcher_for(flow);
            (RuleToolView::Script, ToolDraft::Script { rule })
        }
    };
    model.dirty |= model.ui.open_tool_view(
        tool,
        ToolTarget {
            draft: Some(draft),
            ..ToolTarget::default()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::table::Sort;
    use crate::msg::Msg;
    use crate::views::{frame, status_bar, test};
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use crossterm::event::Event;
    use proxyboy_core::flow::FlowEvent;
    use proxyboy_logic::mock_traffic::{Mock, MockOptions};

    /// `--mock --seed 40 --quiet`: forty flows, some changed by the sample rules.
    fn model(width: u16, height: u16) -> Model {
        let mut model = test::model(width, height);
        let mock = Mock::new(
            MockOptions {
                seed: 40,
                quiet: true,
                ..MockOptions::default()
            },
            1_700_000_000_000,
        );
        let events = mock
            .events()
            .try_recv()
            .expect("the mock replays its flows");
        let _ = model.flows.apply(vec![FlowEvent::Cleared]);
        let _ = model.flows.apply(events);
        model
    }

    fn shot(model: &mut Model) -> String {
        let (w, h) = model.size;
        let t = theme();
        render(w, h, |f| frame::draw(f, model, &t))
    }

    /// The table alone, filling the frame.
    fn table_shot(model: &mut Model) -> String {
        let (w, h) = model.size;
        let t = theme();
        render(w, h, |f| draw(f, f.area(), model, &t))
    }

    fn send(model: &mut Model, event: Event) {
        model.update(Msg::Term(event));
    }

    fn key(model: &mut Model, code: KeyCode) {
        send(model, press(code));
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16, modifiers: KeyModifiers) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers,
        })
    }

    fn row_of(model: &Model, id: u64) -> Rect {
        model
            .frame
            .hit
            .rect(Target::FlowRow(id))
            .expect("the row is drawn")
    }

    fn header_of(model: &Model, key: ColumnKey) -> Rect {
        model
            .frame
            .hit
            .rect(Target::FlowHeader(key))
            .expect("the header is drawn")
    }

    fn rows(model: &Model) -> Vec<u64> {
        model.table.rows().to_vec()
    }

    #[test]
    fn the_table_at_80x24() {
        let mut model = model(80, 24);
        let _ = table_shot(&mut model);
        let ids = rows(&model);
        let pick = ids[ids.len() - 3];
        let _ = model.ui.select([pick], Some(pick));
        insta::assert_snapshot!(table_shot(&mut model));
    }

    #[test]
    fn the_table_at_120x40() {
        let mut model = model(120, 40);
        insta::assert_snapshot!(table_shot(&mut model));
    }

    #[test]
    fn the_table_at_200x60_with_two_optional_columns() {
        let mut model = model(200, 60);
        model.table.layout.shown = vec![ColumnKey::Client, ColumnKey::RequestSize];
        // Mounted first: a mount starts in arrival order.
        let _ = table_shot(&mut model);
        model.table.toggle_sort(ColumnKey::Id);
        insta::assert_snapshot!(table_shot(&mut model));
    }

    #[test]
    fn under_the_full_width_the_optional_columns_hide() {
        let mut model = model(139, 30);
        model.table.layout.shown = vec![ColumnKey::Client];
        let _ = table_shot(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::Client))
            .is_none());
        model.size = (140, 30);
        let _ = table_shot(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::Client))
            .is_some());
    }

    #[test]
    fn nothing_captured_and_nothing_matching_say_so() {
        let mut model = test::model(80, 10);
        let _ = model.flows.apply(vec![FlowEvent::Cleared]);
        let out = table_shot(&mut model);
        assert!(out.contains("Nothing captured yet. Point a device at"));
        assert!(out.contains("192.168.1.20:9090, or type connect."));
        let mut model = model_with_filter();
        let out = table_shot(&mut model);
        assert!(out.contains("No flow matches. Pick another source, or relax the"));
    }

    fn model_with_filter() -> Model {
        let mut model = model(80, 10);
        let _ = model.ui.set_find_open(true);
        let _ = model
            .ui
            .set_text_filter(|f| f.text = "no such flow anywhere".into());
        model
    }

    #[test]
    fn only_the_rows_in_view_are_built_even_with_ten_thousand() {
        let mut model = test::model(120, 40);
        let flows: Vec<FlowSummary> = (1..=10_000)
            .map(|id| crate::model::flows::test_data::flow(id, "a.test", "http", Some(200)))
            .collect();
        let _ = model.flows.apply(vec![FlowEvent::Upsert { flows }]);
        let _ = model
            .ui
            .set_detail_layout(crate::model::ui::DetailLayout::Hidden);
        let _ = shot(&mut model);
        let drawn = (1..=10_000)
            .filter(|id| model.frame.hit.rect(Target::FlowRow(*id)).is_some())
            .count();
        // A new list starts at its end.
        assert_eq!(drawn, model.table.height);
        assert!(model.frame.hit.rect(Target::FlowRow(10_000)).is_some());
        assert!(model.frame.hit.rect(Target::FlowRow(1)).is_none());
    }

    #[test]
    fn the_arrows_and_the_vim_keys_move_the_selection() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        let ids = rows(&model);
        key(&mut model, KeyCode::Down);
        assert_eq!(model.ui.selected(), [ids[0]]);
        key(&mut model, KeyCode::Char('j'));
        key(&mut model, KeyCode::Char('j'));
        assert_eq!(model.ui.selected(), [ids[2]]);
        key(&mut model, KeyCode::Char('k'));
        assert_eq!(model.ui.focused_id, Some(ids[1]));
        // Shift adds the next rows; Ctrl does not change what ↓ does.
        send(&mut model, press_with(KeyCode::Down, KeyModifiers::SHIFT));
        send(&mut model, press_with(KeyCode::Down, KeyModifiers::SHIFT));
        assert_eq!(model.ui.selected(), [ids[1], ids[2], ids[3]]);
        send(&mut model, press_with(KeyCode::Down, KeyModifiers::CONTROL));
        assert_eq!(model.ui.selected(), [ids[4]]);
        key(&mut model, KeyCode::Char('G'));
        assert_eq!(model.ui.focused_id, ids.last().copied());
        key(&mut model, KeyCode::Char('g'));
        assert_eq!(model.ui.focused_id, Some(ids[0]));
        key(&mut model, KeyCode::PageDown);
        let page = model.table.height;
        assert_eq!(model.ui.focused_id, Some(ids[page]));
        send(
            &mut model,
            press_with(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        assert_eq!(model.ui.focused_id, Some(ids[page - page / 2]));
        key(&mut model, KeyCode::End);
        let _ = shot(&mut model);
        // The row moved to is in view.
        assert!(model
            .frame
            .hit
            .rect(Target::FlowRow(*ids.last().unwrap()))
            .is_some());
        send(
            &mut model,
            press_with(KeyCode::Char('a'), KeyModifiers::CONTROL),
        );
        assert_eq!(model.ui.selected().len(), ids.len());
        assert_eq!(model.ui.focused_id, ids.last().copied());
    }

    #[test]
    fn clicks_select_one_a_range_or_toggle() {
        let mut model = model(120, 40);
        let _ = model
            .ui
            .set_detail_layout(crate::model::ui::DetailLayout::Hidden);
        model.focus = Focus::Sources;
        let _ = shot(&mut model);
        model.table.offset = 0;
        let _ = shot(&mut model);
        let ids = rows(&model);
        let at = |model: &Model, i: usize| {
            let r = row_of(model, ids[i]);
            (r.x + 10, r.y)
        };
        let (x, y) = at(&model, 1);
        send(&mut model, click_at(x, y));
        assert_eq!(model.focus, Focus::Flows);
        assert_eq!(model.ui.selected(), [ids[1]]);
        let (x, y) = at(&model, 4);
        let down = MouseEventKind::Down(MouseButton::Left);
        send(&mut model, mouse(down, x, y, KeyModifiers::SHIFT));
        assert_eq!(model.ui.selected(), &ids[1..=4]);
        assert_eq!(model.ui.focused_id, Some(ids[1]));
        let (x, y) = at(&model, 2);
        send(&mut model, mouse(down, x, y, KeyModifiers::CONTROL));
        assert_eq!(model.ui.selected(), [ids[1], ids[3], ids[4]]);
        let (x, y) = at(&model, 6);
        send(&mut model, mouse(down, x, y, KeyModifiers::CONTROL));
        assert_eq!(model.ui.selected(), [ids[1], ids[3], ids[4], ids[6]]);
        assert_eq!(model.ui.focused_id, Some(ids[6]));
    }

    #[test]
    fn follow_selects_what_arrives_and_a_click_turns_it_off() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        let _ = model.ui.set_follow(true);
        let next = crate::model::flows::test_data::flow(500, "new.test", "http", None);
        model.update(Msg::Flows(vec![FlowEvent::Upsert { flows: vec![next] }]));
        assert_eq!(model.ui.selected(), [500]);
        let _ = shot(&mut model);
        assert!(model.frame.hit.rect(Target::FlowRow(500)).is_some());
        // The arrows move the selection and leave follow on, as the app's do.
        key(&mut model, KeyCode::Up);
        assert!(model.ui.follow);
        let another = crate::model::flows::test_data::flow(501, "new.test", "http", None);
        model.update(Msg::Flows(vec![FlowEvent::Upsert {
            flows: vec![another],
        }]));
        assert_eq!(model.ui.selected(), [501]);
        let _ = shot(&mut model);
        let r = row_of(&model, 500);
        send(&mut model, click_at(r.x + 10, r.y));
        assert!(!model.ui.follow);
        assert_eq!(model.ui.selected(), [500]);
        let last = crate::model::flows::test_data::flow(502, "new.test", "http", None);
        model.update(Msg::Flows(vec![FlowEvent::Upsert { flows: vec![last] }]));
        assert_eq!(model.ui.selected(), [500]);
    }

    #[test]
    fn without_follow_the_list_keeps_to_the_bottom_only_when_parked_there() {
        let mut model = model(120, 20);
        let _ = model
            .ui
            .set_detail_layout(crate::model::ui::DetailLayout::Hidden);
        let _ = shot(&mut model);
        let bottom = model.table.offset;
        assert!(bottom > 0);
        let next = crate::model::flows::test_data::flow(500, "new.test", "http", None);
        model.update(Msg::Flows(vec![FlowEvent::Upsert { flows: vec![next] }]));
        let _ = shot(&mut model);
        assert_eq!(model.table.offset, bottom + 1);
        // Scrolled up by the wheel, new rows leave it where it is.
        let r = row_of(&model, 500);
        send(
            &mut model,
            mouse(MouseEventKind::ScrollUp, r.x + 3, r.y, KeyModifiers::NONE),
        );
        assert_eq!(model.table.offset, bottom + 1 - 3);
        let after = crate::model::flows::test_data::flow(501, "new.test", "http", None);
        model.update(Msg::Flows(vec![FlowEvent::Upsert { flows: vec![after] }]));
        let _ = shot(&mut model);
        assert_eq!(model.table.offset, bottom + 1 - 3);
        assert!(model.ui.selected().is_empty());
    }

    #[test]
    fn a_header_click_sorts_and_turns_the_sort_around() {
        let mut model = model(200, 60);
        let _ = shot(&mut model);
        let focus = model.focus;
        let host = header_of(&model, ColumnKey::Host);
        send(&mut model, click_at(host.x + 1, host.y));
        assert_eq!(
            model.table.sort,
            Sort {
                key: ColumnKey::Host,
                ascending: true
            }
        );
        // The header does not take the focus.
        assert_eq!(model.focus, focus);
        let hosts = |model: &Model| -> Vec<String> {
            rows(model)
                .iter()
                .map(|id| model.flows.by_id[id].host.clone())
                .collect()
        };
        let sorted = hosts(&model);
        let mut expected = sorted.clone();
        expected.sort();
        assert_eq!(sorted, expected);
        let out = shot(&mut model);
        assert!(out.contains("HOST ▲"));
        send(&mut model, click_at(host.x + 1, host.y));
        assert!(!model.table.sort.ascending);
        assert!(shot(&mut model).contains("HOST ▾"));
        let mut reversed = hosts(&model);
        reversed.reverse();
        assert_eq!(reversed.first(), expected.first());
        // `#` ascending is arrival order and shows no mark.
        let id = header_of(&model, ColumnKey::Id);
        send(&mut model, click_at(id.x, id.y));
        assert_eq!(model.table.sort.key, ColumnKey::Id);
        send(&mut model, click_at(id.x, id.y));
        assert!(shot(&mut model).contains("# ▾"));
    }

    #[test]
    fn esc_comes_back_to_the_table_then_clears_the_selection() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        key(&mut model, KeyCode::Down);
        send(
            &mut model,
            press_with(KeyCode::Char('f'), KeyModifiers::CONTROL),
        );
        assert_eq!(model.focus, Focus::Find);
        // In the find row the letters are typed, not the table's.
        let before = model.ui.selected().to_vec();
        key(&mut model, KeyCode::Char('j'));
        assert_eq!(model.ui.selected(), before);
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.focus, Focus::Flows);
        assert_eq!(model.ui.selected(), before);
        key(&mut model, KeyCode::Esc);
        assert!(model.ui.selected().is_empty());
        assert_eq!(model.focus, Focus::Flows);
    }

    #[test]
    fn space_pauses_and_delete_removes_the_selection() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        let ids = rows(&model);
        key(&mut model, KeyCode::Down);
        send(&mut model, press_with(KeyCode::Down, KeyModifiers::SHIFT));
        key(&mut model, KeyCode::Char(' '));
        key(&mut model, KeyCode::Delete);
        let asked = model.take_requests();
        assert!(matches!(
            asked.as_slice(),
            [HostRequest::SetCapturing(false), HostRequest::ClearFlows(Some(gone))] if gone == &ids[..2]
        ));
        assert!(model.ui.selected().is_empty());
        // Nothing selected: Delete asks for nothing.
        key(&mut model, KeyCode::Backspace);
        assert!(model.take_requests().is_empty());
    }

    fn labels(model: &Model) -> Vec<String> {
        model
            .frame
            .menu
            .as_ref()
            .expect("a menu is open")
            .items
            .iter()
            .map(|item| match item {
                MenuItem::Item(entry) => entry.label.clone(),
                MenuItem::Separator => "-".into(),
            })
            .collect()
    }

    fn choose(model: &mut Model, label: &str) {
        let _ = shot(model);
        let index = labels(model).iter().position(|l| l == label).unwrap();
        let r = model.frame.hit.rect(Target::MenuItem(index)).unwrap();
        send(model, click_at(r.x + 1, r.y));
    }

    #[test]
    fn the_row_menu_has_the_apps_items_and_does_what_they_say() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        let ids = rows(&model);
        let last = *ids.last().unwrap();
        let r = row_of(&model, last);
        let right = MouseEventKind::Down(MouseButton::Right);
        send(&mut model, mouse(right, r.x + 5, r.y, KeyModifiers::NONE));
        assert_eq!(model.focus, Focus::Popup);
        assert_eq!(model.ui.selected(), [last]);
        let host = model.flows.by_id[&last].host.clone();
        assert_eq!(
            labels(&model),
            [
                "Copy URL",
                "Copy as cURL",
                "Copy response body",
                "-",
                "Mock this answer…",
                "Redirect this host…",
                "Change with a script…",
                "-",
                &format!("Pin {host}"),
                "Delete",
            ]
        );
        insta::assert_snapshot!("row_menu", shot(&mut model));
        choose(&mut model, "Copy URL");
        assert_eq!(model.focus, Focus::Flows);
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("URL copied")
        );

        // Copy as cURL waits for the flow's detail.
        let _ = shot(&mut model);
        let r = row_of(&model, last);
        send(&mut model, mouse(right, r.x + 5, r.y, KeyModifiers::NONE));
        choose(&mut model, "Copy as cURL");
        assert!(
            matches!(model.take_requests().as_slice(), [HostRequest::GetFlow(id)] if *id == last)
        );
        let detail = FlowDetail {
            summary: model.flows.by_id[&last].clone(),
            request_headers: vec![],
            response_headers: vec![],
            request_body: None,
            response_body: None,
            status_text: None,
            upstream_url: None,
            requested_url: None,
        };
        model.update(Msg::Host(crate::msg::HostResult::FlowDetail {
            id: last,
            detail: Some(Box::new(detail)),
        }));
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("cURL command copied")
        );

        // Pin, then the label says Unpin.
        let _ = shot(&mut model);
        let r = row_of(&model, last);
        send(&mut model, mouse(right, r.x + 5, r.y, KeyModifiers::NONE));
        choose(&mut model, &format!("Pin {host}"));
        assert!(model.ui.pinned_hosts.contains(&host));
        let _ = shot(&mut model);
        let _ = shot(&mut model);
        let r = row_of(&model, last);
        send(&mut model, mouse(right, r.x + 5, r.y, KeyModifiers::NONE));
        assert!(labels(&model).contains(&format!("Unpin {host}")));
        key(&mut model, KeyCode::Esc);
        assert!(model.frame.menu.is_none());
        assert_eq!(model.focus, Focus::Flows);

        // Redirect this host… opens Redirects with a draft for the flow.
        let _ = shot(&mut model);
        let r = row_of(&model, last);
        send(&mut model, mouse(right, r.x + 5, r.y, KeyModifiers::NONE));
        choose(&mut model, "Redirect this host…");
        assert_eq!(
            model.ui.view,
            crate::model::ui::View::Rule(RuleToolView::Redirect)
        );
        // The screen took the request as it opened (WP11).
        let request = crate::screens::rules::test::request(&model).unwrap();
        let Some(ToolDraft::Redirect { rule }) = &request.draft else {
            panic!("a redirect draft");
        };
        assert!(rule.matcher.url.contains(&host));
    }

    #[test]
    fn with_two_rows_selected_the_menu_offers_the_diffs_and_deletes_both() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        let ids = rows(&model);
        let n = ids.len();
        let _ = model.ui.select([ids[n - 1], ids[n - 2]], Some(ids[n - 1]));
        let _ = shot(&mut model);
        // The menu key opens it for the focused row, which is in the selection.
        key(&mut model, KeyCode::Menu);
        let got = labels(&model);
        assert_eq!(&got[3..6], ["-", "Diff answers", "Diff requests"]);
        assert_eq!(got.last().map(String::as_str), Some("Delete 2 flows"));
        choose(&mut model, "Diff answers");
        let asked = model.take_requests();
        assert_eq!(
            asked
                .iter()
                .filter(|r| matches!(r, HostRequest::GetFlow(_)))
                .count(),
            2
        );
        // Shift+F10 too; Delete 2 flows removes both.
        let mut model = self::model(120, 40);
        let _ = shot(&mut model);
        let _ = model.ui.select([ids[n - 1], ids[n - 2]], Some(ids[n - 1]));
        send(&mut model, press_with(KeyCode::F(10), KeyModifiers::SHIFT));
        choose(&mut model, "Delete 2 flows");
        assert!(matches!(
            model.take_requests().as_slice(),
            [HostRequest::ClearFlows(Some(gone))] if gone.len() == 2
        ));
    }

    #[test]
    fn the_header_menu_shows_and_hides_the_optional_columns() {
        let mut model = model(200, 60);
        let _ = shot(&mut model);
        let host = header_of(&model, ColumnKey::Host);
        let right = MouseEventKind::Down(MouseButton::Right);
        send(&mut model, mouse(right, host.x, host.y, KeyModifiers::NONE));
        assert_eq!(labels(&model), ["Client", "Request size", "Start time"]);
        choose(&mut model, "Client");
        assert_eq!(model.table.layout.shown, [ColumnKey::Client]);
        let _ = shot(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::Client))
            .is_some());
        send(&mut model, mouse(right, host.x, host.y, KeyModifiers::NONE));
        let menu = model.frame.menu.as_ref().unwrap();
        assert!(matches!(&menu.items[0], MenuItem::Item(e) if e.checked == Some(true)));
        assert!(matches!(&menu.items[1], MenuItem::Item(e) if e.checked == Some(false)));
    }

    #[test]
    fn dragging_an_edge_resizes_and_a_double_click_resets() {
        let mut model = model(200, 60);
        let _ = shot(&mut model);
        let method = header_of(&model, ColumnKey::Method);
        let edge = model
            .frame
            .hit
            .rect(Target::FlowEdge(ColumnKey::Method))
            .unwrap();
        assert_eq!(edge.x, method.x + method.width);
        let (x, y) = (edge.x, edge.y);
        let none = KeyModifiers::NONE;
        send(
            &mut model,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y, none),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Drag(MouseButton::Left), x + 4, y, none),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Up(MouseButton::Left), x + 4, y, none),
        );
        assert_eq!(model.table.layout.widths.get(&ColumnKey::Method), Some(&11));
        let _ = shot(&mut model);
        assert_eq!(header_of(&model, ColumnKey::Method).width, 11);
        // Flowing HOST becomes a fixed track from what was drawn.
        let host_edge = model
            .frame
            .hit
            .rect(Target::FlowEdge(ColumnKey::Host))
            .unwrap();
        let drawn = header_of(&model, ColumnKey::Host).width;
        let (x, y) = (host_edge.x, host_edge.y);
        send(
            &mut model,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y, none),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Drag(MouseButton::Left), x - 2, y, none),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Up(MouseButton::Left), x - 2, y, none),
        );
        assert_eq!(
            model.table.layout.widths.get(&ColumnKey::Host),
            Some(&(drawn - 2))
        );
        // Two presses in a row on the edge: back to the starting width.
        let _ = shot(&mut model);
        let edge = model
            .frame
            .hit
            .rect(Target::FlowEdge(ColumnKey::Method))
            .unwrap();
        for _ in 0..2 {
            send(
                &mut model,
                mouse(
                    MouseEventKind::Down(MouseButton::Left),
                    edge.x,
                    edge.y,
                    none,
                ),
            );
            send(
                &mut model,
                mouse(MouseEventKind::Up(MouseButton::Left), edge.x, edge.y, none),
            );
        }
        assert!(!model.table.layout.widths.contains_key(&ColumnKey::Method));
    }

    #[test]
    fn tab_reaches_the_headers_which_sort_and_the_edges_which_resize() {
        let mut model = model(200, 60);
        let _ = model
            .ui
            .set_detail_layout(crate::model::ui::DetailLayout::Hidden);
        let _ = shot(&mut model);
        // Back from the grid: the last column's edge, then its header.
        key(&mut model, KeyCode::BackTab);
        assert_eq!(model.focus, Focus::FlowEdge(ColumnKey::DurationMs));
        key(&mut model, KeyCode::BackTab);
        assert_eq!(model.focus, Focus::FlowHeader(ColumnKey::DurationMs));
        model.focus = Focus::FlowHeader(ColumnKey::Host);
        key(&mut model, KeyCode::Enter);
        assert_eq!(
            model.table.sort,
            Sort {
                key: ColumnKey::Host,
                ascending: true
            }
        );
        key(&mut model, KeyCode::Char(' '));
        assert!(!model.table.sort.ascending);
        // Space on a header sorts; it does not pause.
        assert!(model.take_requests().is_empty());
        let _ = shot(&mut model);
        assert_eq!(
            status_bar::focus_hint(&model).as_deref(),
            Some("Right-click to choose the columns")
        );

        key(&mut model, KeyCode::Tab);
        assert_eq!(model.focus, Focus::FlowEdge(ColumnKey::Host));
        let method = header_of(&model, ColumnKey::Method).width;
        model.focus = Focus::FlowEdge(ColumnKey::Method);
        key(&mut model, KeyCode::Right);
        assert_eq!(
            model.table.layout.widths.get(&ColumnKey::Method),
            Some(&(method + 1))
        );
        send(&mut model, press_with(KeyCode::Left, KeyModifiers::SHIFT));
        assert_eq!(
            model.table.layout.widths.get(&ColumnKey::Method),
            Some(
                &(method + 1)
                    .saturating_sub(10)
                    .max(crate::model::table::MIN_COLUMN_WIDTH)
            )
        );
        let out = shot(&mut model);
        assert!(out.contains('│'));
        assert_eq!(
            status_bar::focus_hint(&model).as_deref(),
            Some("Drag to resize, double-click to reset")
        );

        // The menu key on a header or an edge: the menu of columns.
        send(&mut model, press_with(KeyCode::F(10), KeyModifiers::SHIFT));
        assert_eq!(labels(&model), ["Client", "Request size", "Start time"]);
        key(&mut model, KeyCode::Esc);
        model.focus = Focus::FlowHeader(ColumnKey::Path);
        key(&mut model, KeyCode::Menu);
        assert_eq!(labels(&model), ["Client", "Request size", "Start time"]);
    }

    #[test]
    fn a_header_tabbed_to_off_screen_is_scrolled_into_view() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::DurationMs))
            .is_none());
        model.focus = Focus::FlowHeader(ColumnKey::DurationMs);
        let _ = shot(&mut model);
        assert!(model.table.first_column > 0);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::DurationMs))
            .is_some());
        model.focus = Focus::FlowHeader(ColumnKey::Id);
        let _ = shot(&mut model);
        assert_eq!(model.table.first_column, 0);
    }

    #[test]
    fn a_narrow_table_scrolls_sideways_by_whole_columns() {
        let mut model = model(120, 40);
        let _ = shot(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::Id))
            .is_some());
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::DurationMs))
            .is_none());
        key(&mut model, KeyCode::Right);
        let _ = shot(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::FlowHeader(ColumnKey::Id))
            .is_none());
        assert_eq!(model.table.first_column, 1);
        key(&mut model, KeyCode::Left);
        key(&mut model, KeyCode::Left);
        assert_eq!(model.table.first_column, 0);
        // Wide enough, nothing scrolls.
        let mut model = self::model(200, 60);
        let _ = model
            .ui
            .set_detail_layout(crate::model::ui::DetailLayout::Hidden);
        key(&mut model, KeyCode::Right);
        let _ = shot(&mut model);
        assert_eq!(model.table.first_column, 0);
    }

    #[test]
    fn no_cell_is_drawn_wider_than_its_column_with_wide_glyphs() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let mut model = test::model(200, 12);
        let mut flow =
            crate::model::flows::test_data::flow(7, "日本語のホスト.example", "https", Some(503));
        flow.path = "/検索/結果?q=東京タワー&lang=日本語".into();
        flow.client = "アプリ名前長い".into();
        flow.method = "PROPFIND".into();
        flow.tags = vec![FlowTag::Redirect, FlowTag::Script, FlowTag::Mock];
        flow.request_size = 123_456_789;
        flow.response_size = Some(987_654_321);
        flow.duration_ms = Some(98_765);
        let _ = model.flows.apply(vec![
            FlowEvent::Cleared,
            FlowEvent::Upsert {
                flows: vec![flow.clone()],
            },
        ]);
        let t = theme();
        // Every column at every width from nothing to thirty: never wider.
        for column in &COLUMNS {
            for w in 0..30 {
                let line = cell(column, &flow, w, Some(t.wire), t.bg, &t);
                assert!(line.width() <= w, "{:?} at {w}: {:?}", column.key, line);
            }
        }
        // Drawn: the gap after every column stays blank, at several table widths.
        model.table.layout.shown = vec![
            ColumnKey::Client,
            ColumnKey::RequestSize,
            ColumnKey::StartedAt,
        ];
        for width in [60, 90, 140, 200] {
            let mut terminal = Terminal::new(TestBackend::new(width, 4)).unwrap();
            model.size = (width, 4);
            terminal
                .draw(|f| draw(f, f.area(), &mut model, &t))
                .unwrap();
            let buffer = terminal.backend().buffer().clone();
            let y = row_of(&model, 7).y;
            for (_, x, w) in model.table.drawn.clone() {
                let gap = x + w;
                if gap < width {
                    assert_eq!(
                        buffer[(gap, y)].symbol(),
                        " ",
                        "the gap at {gap} on {width}"
                    );
                }
            }
        }
    }
}
