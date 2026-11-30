//! Trace: the lines an app sends, between the flows it makes, in the order they
//! happened. Port of `crates/proxyboy-app/src/screens/trace/mod.rs` (TraceScreen.tsx):
//! the heading with the Show choice, the filters (`filters`, TraceFilters.tsx), the list
//! (`list`, TraceList.tsx) and the column beside it (`detail`, TraceDetail.tsx), and the
//! status bar's counts (`status`). What the screen derives and keeps is
//! `model::trace`.
//!
//! The parts are the three stops of `views/tab_order.rs` (filters, list, detail); inside
//! the filters and the detail Tab walks their controls in the app's order and leaves
//! after the last, as the find row does. Esc goes back one step: out of the text filter
//! (clearing its text first, as the app does), then off Trace to capture.
//!
//! What differs from the app, and why:
//! - Under 100 columns the detail goes below the list instead of beside it, as capture's
//!   inspector does (ARCHITECTURE.md D6); the app's column is 320 px, 280 px under 1100.
//! - Rows are one terminal row each; the app's lines are taller than its flows (34 and
//!   26 px), here the lines keep their stripe.
//! - Icons have no counterpart (D7): the close button is `[✗]`, the clear button `✗`,
//!   the snippet's copy button `[copy]`, `↩` is written `Enter` and `⌫` `Backspace`.
//!   The curly quotes around "Accept trace lines from apps" are straight quotes.
//! - The message and the snippet are wrapped text, as the app shows them; there is no
//!   text selection in a terminal, so the copy buttons and the menu are the way out.

mod detail;
mod filters;
mod list;
#[cfg(test)]
mod tests;

use crossterm::event::{Event, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use proxyboy_logic::trace_copy::{copied_message, COPY_FAILED};

use crate::model::frame::Target;
use crate::model::trace::{status_counts, TraceCommand, TraceHit};
use crate::model::{Focus, Model, ScreenPart};
use crate::theme::Theme;
use crate::views::frame::{FULL_TABLE, NARROW};
use crate::widgets::segmented::{segmented, SegmentedOption};
use crate::widgets::{rows, truncate, width};

pub(crate) const FILTERS: Focus = Focus::Screen(ScreenPart::TraceFilters);
pub(crate) const LIST: Focus = Focus::Screen(ScreenPart::TraceList);
pub(crate) const DETAIL: Focus = Focus::Screen(ScreenPart::TraceDetail);

const TITLE: &str = "Trace";
const SUBTITLE: &str = "What your app said it was doing, between the calls it made.";
const SHOW: [&str; 2] = ["Lines and flows", "Lines only"];

// ---------------------------------------------------------------------------- reading

/// What the status bar says under the trace.
pub fn status(model: &Model) -> String {
    status_counts(
        model.trace.shown_lines(),
        model.flows.trace_lines.len(),
        model.ui.selected().len(),
    )
}

/// Whether the keyboard is in the text filter.
pub fn typing(model: &Model) -> bool {
    filters::typing(model)
}

/// Closed details leave only while there is a row they would show: once the rows are
/// cleared, the column is back with how to send a line.
pub fn detail_shown(model: &Model) -> bool {
    let has_focused = model.ui.focused_id.is_some_and(|id| {
        model.flows.trace_lines.contains_key(&id) || model.flows.by_id.contains_key(&id)
    });
    !(model.ui.detail_closed && has_focused)
}

/// The screen's stops between the bars, in order.
pub fn stops(model: &Model) -> Vec<Focus> {
    let mut stops = vec![FILTERS, LIST];
    if detail_shown(model) {
        stops.push(DETAIL);
    }
    stops
}

/// Tab has just put the keyboard on a part: its first control, or its last going back.
pub fn entered(model: &mut Model, forward: bool) {
    if model.focus == FILTERS {
        filters::entered(model, forward);
    } else if model.focus == DETAIL {
        detail::entered(model, forward);
    }
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    // What changed since the last message (a command run outside the loop) shows too.
    let _ = model.trace.refresh(&model.flows, &mut model.ui);
    f.render_widget(Block::new().style(theme.page()), area);
    model.trace.hits.clear();
    model.trace.list_area = Rect::default();
    model.trace.detail_area = Rect::default();
    if area.width < 20 || area.height < 6 {
        return;
    }
    // `px-6 py-5 gap-5`: a column each side; the rows of air only where there is room.
    let gap = u16::from(area.height >= 30);
    let page = Rect::new(
        area.x + 1,
        area.y + gap,
        area.width - 2,
        area.height.saturating_sub(gap * 2),
    );
    let bottom = page.bottom();
    let rest = |y: u16| Rect::new(page.x, y, page.width, bottom.saturating_sub(y));

    let mut y = page.y;
    heading(f, rows(page, 0, 1), model, theme);
    y += 1 + gap;
    let used = filters::draw(f, rest(y), model, theme);
    model.frame.hit.push(
        Rect::new(page.x, page.y, page.width, y + used - page.y),
        Target::Region(FILTERS),
    );
    y += used + gap;

    let work = rest(y);
    if work.height < 3 {
        return;
    }
    let (list_area, detail_area) = if !detail_shown(model) {
        (work, None)
    } else if area.width >= NARROW {
        // `w-[320px] max-[1100px]:w-[280px]`, `gap-5`.
        let w = if area.width >= FULL_TABLE { 46 } else { 38 };
        let list_w = work.width.saturating_sub(w + 2);
        (
            Rect::new(work.x, work.y, list_w, work.height),
            Some(Rect::new(work.x + list_w + 2, work.y, w, work.height)),
        )
    } else {
        let detail_h = (work.height * 11 / 20)
            .max(8)
            .min(work.height.saturating_sub(4));
        let list_h = work.height - detail_h;
        (
            Rect::new(work.x, work.y, work.width, list_h),
            Some(Rect::new(work.x, work.y + list_h, work.width, detail_h)),
        )
    };
    list::draw(f, list_area, model, theme);
    model.frame.hit.push(list_area, Target::Region(LIST));
    if let Some(detail_area) = detail_area {
        model.frame.hit.push(detail_area, Target::Region(DETAIL));
        detail::draw(f, detail_area, model, theme);
    }
}

/// "Trace", what it is, and the Show choice at the right (`flex-wrap`: the sentence is
/// what gives way).
fn heading(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    let show = model.ui.trace_filter.show_requests;
    let focused = model.focus == FILTERS && model.trace.filter_stop == filters::show_stop();
    let choice = segmented(
        SHOW.iter()
            .map(|label| SegmentedOption::new(*label))
            .collect(),
        if show { 0 } else { 1 },
        "Show",
    )
    .focused(focused);
    let choice_w = choice.width().min(area.width);
    let title_w = width(TITLE) as u16;
    let mut spans = vec![Span::styled(
        TITLE,
        theme.text().add_modifier(Modifier::BOLD),
    )];
    let room = area.width.saturating_sub(title_w + 2 + choice_w + 2) as usize;
    if room >= 8 {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(truncate(SUBTITLE, room), theme.muted_text()));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    let x = area.right().saturating_sub(choice_w);
    if x > area.x + title_w {
        let at = Rect::new(x, area.y, choice_w, 1);
        choice.draw(f, at, theme);
        // `[`, ` Lines and flows `, `│`, ` Lines only `, `]`.
        let first = width(SHOW[0]) as u16 + 2;
        let second = width(SHOW[1]) as u16 + 2;
        model
            .trace
            .hits
            .push((Rect::new(x + 1, area.y, first, 1), TraceHit::Show(0)));
        model.trace.hits.push((
            Rect::new(x + 2 + first, area.y, second, 1),
            TraceHit::Show(1),
        ));
    }
}

// ----------------------------------------------------------------------------- events

/// A key while one of the screen's parts has the focus; true when it took it.
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    if model.focus == FILTERS {
        filters::handle_key(model, key, event)
    } else if model.focus == LIST {
        list::handle_key(model, key)
    } else if model.focus == DETAIL {
        detail::handle_key(model, key)
    } else {
        false
    }
}

/// A bracketed paste into the text filter.
pub fn handle_paste(model: &mut Model, text: &str) {
    filters::handle_paste(model, text);
}

/// The control a press lands on, from the last draw.
fn hit_at(model: &Model, at: Position) -> Option<TraceHit> {
    model
        .trace
        .hits
        .iter()
        .rev()
        .find(|(rect, _)| rect.contains(at))
        .map(|(_, hit)| hit.clone())
}

/// The mouse over the screen; true when the screen took it.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    let hit = hit_at(model, at);
    match mouse.kind {
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            let down = mouse.kind == MouseEventKind::ScrollDown;
            if model.trace.list_area.contains(at) {
                list::wheel(model, down);
                true
            } else if model.trace.detail_area.contains(at) {
                detail::wheel(model, down);
                true
            } else {
                false
            }
        }
        MouseEventKind::Down(MouseButton::Left) => match hit {
            Some(TraceHit::Show(index)) => {
                filters::set_show(model, index == 0);
                true
            }
            Some(TraceHit::Filter(stop)) => filters::press(model, stop, event),
            Some(TraceHit::Row(id)) => {
                list::row_mouse_down(model, id, mouse.modifiers);
                true
            }
            Some(TraceHit::Detail(stop)) => detail::click(model, stop, mouse),
            None => false,
        },
        MouseEventKind::Down(MouseButton::Right) => match hit {
            Some(TraceHit::Row(id)) => {
                list::row_context_menu(model, id, at, mouse.modifiers);
                true
            }
            _ => false,
        },
        _ => false,
    }
}

// --------------------------------------------------------------------------- commands

/// What an item of a row's menu does, once the menu has closed.
pub fn run_command(model: &mut Model, command: TraceCommand) {
    match command {
        TraceCommand::Copy { text, what } => copy_text(model, &text, what),
        TraceCommand::OpenFlow(id) => open_flow(model, id),
        TraceCommand::Delete(ids) => list::remove(model, ids),
    }
}

/// `copyText` of copy.ts: the clipboard, then `{what} copied`, or why not.
pub(crate) fn copy_text(model: &mut Model, text: &str, what: &str) {
    // The tests do not touch the machine's clipboard.
    let result = if cfg!(test) {
        Ok(())
    } else {
        crate::widgets::clipboard::copy(text)
    };
    match result {
        Ok(()) => model.toast(copied_message(what)),
        Err(_) => model.toast(COPY_FAILED),
    }
}

/// `ui.open_flow`: the flow shown in capture, every filter that could hide it dropped.
pub(crate) fn open_flow(model: &mut Model, id: u64) {
    model.dirty |= model.ui.open_flow(id);
}
