//! `TraceFilters` of `crates/proxyboy-app/src/screens/trace/filters.rs`
//! (TraceFilters.tsx): the LEVEL and TAG chips, then the text filter, which Ctrl+F and
//! `trace <text>` reach (`Model::focus_filter_text` and `Ui.trace_filter.text`). The
//! Show choice of the heading is the first stop of this part, as it comes first in the
//! app's Tab order.
//!
//! Esc in the field clears the text and stays there; in an empty field it leaves it
//! (the Esc chain of WP5: field, list, capture). A click on a chip toggles it without
//! taking the keyboard (`prevent_default`); the clear button gives the keyboard to the
//! list, since it goes with the text.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use proxyboy_core::TraceLevel;

use super::{FILTERS, LIST};
use crate::model::trace::{
    level_lit, offered_tags, toggle_level, toggle_tag, FilterStop, TraceHit, LEVELS,
};
use crate::model::Model;
use crate::theme::Theme;
use crate::views::focused;
use crate::widgets::caption::caption;
use crate::widgets::filter_chip::filter_chip;
use crate::widgets::kbd::kbd;
use crate::widgets::level_badge::{level_color, level_name};
use crate::widgets::{is_activate, truncate, width, WidgetEvent};

/// `w-[220px] min-w-[140px]`, in columns.
const FIELD_WIDTH: u16 = 28;
const FIELD_MIN: u16 = 18;

pub fn show_stop() -> FilterStop {
    FilterStop::Show
}

pub fn typing(model: &Model) -> bool {
    model.focus == FILTERS && model.trace.filter_stop == FilterStop::Text
}

/// The part's controls now, in Tab order.
fn stops(model: &Model) -> Vec<FilterStop> {
    let filter = &model.ui.trace_filter;
    let mut stops = vec![FilterStop::Show];
    stops.extend(LEVELS.iter().map(|level| FilterStop::Level(*level)));
    stops.push(FilterStop::TagAll);
    stops.extend(
        offered_tags(model.trace.seen(), &filter.tags)
            .into_iter()
            .map(FilterStop::Tag),
    );
    stops.push(FilterStop::Text);
    if !filter.text.is_empty() {
        stops.push(FilterStop::Clear);
    }
    stops
}

pub fn entered(model: &mut Model, forward: bool) {
    let stops = stops(model);
    let stop = if forward { stops.first() } else { stops.last() };
    model.trace.filter_stop = stop.cloned().unwrap_or_default();
}

/// A control that went (the clear button with the text, a tag whose lines are gone)
/// leaves the keyboard on the text field.
fn sync(model: &mut Model) {
    if !stops(model).contains(&model.trace.filter_stop) {
        model.trace.filter_stop = FilterStop::Text;
    }
    model.trace.text.focused = typing(model);
}

// ---------------------------------------------------------------------------- drawing

/// A placed control of the row: its spans, where it goes, what a press does.
struct Item {
    spans: Vec<Span<'static>>,
    width: u16,
    /// The columns before it: the row's `gap-2`, `ml-3` before TAG.
    gap: u16,
    hit: Option<TraceHit>,
}

/// `LevelChip`: lit in the level's colour on the raised surface, else faint.
fn level_chip(level: TraceLevel, lit: bool, has_focus: bool, theme: &Theme) -> Vec<Span<'static>> {
    let edge = Style::new().fg(if has_focus { theme.wire } else { theme.strong });
    let label = if lit {
        Style::new()
            .fg(level_color(level, theme))
            .bg(theme.raised)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(theme.faint)
    };
    vec![
        Span::styled("[", edge),
        Span::styled(level_name(level), label),
        Span::styled("]", edge),
    ]
}

/// Draws the chips and the text field, wrapping as `flex-wrap` does. Rows used.
pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) -> u16 {
    sync(model);
    if area.width == 0 || area.height == 0 {
        return 0;
    }
    let filter = model.ui.trace_filter.clone();
    let has = |stop: &FilterStop| model.focus == FILTERS && model.trace.filter_stop == *stop;

    let mut items: Vec<Item> = Vec::new();
    let text_item = |spans: Vec<Span<'static>>, gap: u16, hit: Option<TraceHit>| {
        let width = spans.iter().map(|s| width(&s.content) as u16).sum();
        Item {
            spans,
            width,
            gap,
            hit,
        }
    };
    items.push(text_item(vec![caption("Level", theme)], 0, None));
    for level in LEVELS {
        let stop = FilterStop::Level(level);
        let spans = level_chip(level, level_lit(&filter.levels, level), has(&stop), theme);
        items.push(text_item(spans, 1, Some(TraceHit::Filter(stop))));
    }
    items.push(text_item(vec![caption("Tag", theme)], 2, None));
    let all = filter_chip(filter.tags.is_empty(), "all")
        .title("Show the lines of every tag")
        .focused(has(&FilterStop::TagAll));
    items.push(text_item(
        all.line(theme, all.width()).spans,
        1,
        Some(TraceHit::Filter(FilterStop::TagAll)),
    ));
    for tag in offered_tags(model.trace.seen(), &filter.tags) {
        let stop = FilterStop::Tag(tag.clone());
        let chip = filter_chip(filter.tags.contains(&tag), tag).focused(has(&stop));
        let max = chip.width().min(area.width);
        items.push(text_item(
            chip.line(theme, max).spans,
            1,
            Some(TraceHit::Filter(stop)),
        ));
    }

    // The chips, row by row.
    let (mut x, mut row) = (0u16, 0u16);
    for item in &items {
        let w = item.width.min(area.width);
        if x > 0 && x + item.gap + w > area.width {
            row += 1;
            x = 0;
        } else if x > 0 {
            x += item.gap;
        }
        if row < area.height {
            let at = Rect::new(area.x + x, area.y + row, w, 1);
            f.render_widget(Paragraph::new(Line::from(item.spans.clone())), at);
            if let Some(hit) = &item.hit {
                model.trace.hits.push((at, hit.clone()));
            }
        }
        x += w;
    }

    // `ml-auto`: the field at the right of the last row, or of a row of its own.
    let left = area.width.saturating_sub(x + 2);
    let field_w = if left >= FIELD_MIN {
        FIELD_WIDTH.min(left)
    } else {
        row += 1;
        FIELD_WIDTH.min(area.width)
    };
    if row < area.height {
        let at = Rect::new(area.right() - field_w, area.y + row, field_w, 1);
        field_box(f, at, model, theme);
    }
    (row + 1).min(area.height)
}

/// The text filter: `[ find      Ctrl+F ]`, or with text `[ cart ✗ ]`; the border wire
/// while it has the keyboard, `border-strong` with text, `border-line` without.
fn field_box(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    let has_text = !model.ui.trace_filter.text.is_empty();
    let in_field = typing(model);
    let edge = Style::new().fg(if in_field {
        theme.wire
    } else if has_text {
        theme.strong
    } else {
        theme.line
    });
    let end: Span<'static> = if has_text {
        let on = model.focus == FILTERS && model.trace.filter_stop == FilterStop::Clear;
        let base = Style::new().fg(theme.faint);
        Span::styled("✗", if on { focused(base, theme) } else { base })
    } else {
        Span::styled(kbd("⌘F"), theme.dim_text())
    };
    let end_w = width(&end.content) as u16;
    f.render_widget(
        Paragraph::new(Span::styled("[", edge)),
        Rect { width: 1, ..area },
    );
    f.render_widget(
        Paragraph::new(Span::styled("]", edge)),
        Rect::new(area.right().saturating_sub(1), area.y, 1, 1),
    );
    // `[`, the input, a space, the end, a space, `]`.
    let input_w = area.width.saturating_sub(4 + end_w);
    let input = Rect::new(area.x + 1, area.y, input_w, 1);
    model.trace.text.draw(f, input, theme);
    model
        .trace
        .hits
        .push((input, TraceHit::Filter(FilterStop::Text)));
    let end_at = Rect::new(area.x + 2 + input_w, area.y, end_w, 1);
    let shown = truncate(&end.content, end_at.width as usize);
    f.render_widget(Paragraph::new(Span::styled(shown, end.style)), end_at);
    if has_text {
        model
            .trace
            .hits
            .push((end_at, TraceHit::Filter(FilterStop::Clear)));
    }
}

// ----------------------------------------------------------------------------- events

pub fn set_show(model: &mut Model, all: bool) {
    if model.ui.trace_filter.show_requests != all {
        model.dirty |= model
            .ui
            .set_trace_filter(|filter| filter.show_requests = all);
    }
}

fn set_text(model: &mut Model, text: String) {
    if model.ui.trace_filter.text != text {
        model.dirty |= model.ui.set_trace_filter(|filter| filter.text = text);
    }
}

/// The clear button: the text goes, and the keyboard with it to the list.
fn clear(model: &mut Model) {
    set_text(model, String::new());
    model.trace.text.set_text("");
    model.focus = LIST;
    model.dirty = true;
}

fn toggle(model: &mut Model, stop: &FilterStop) {
    match stop {
        FilterStop::Level(level) => {
            let levels = toggle_level(&model.ui.trace_filter.levels, *level);
            model.dirty |= model.ui.set_trace_filter(|filter| filter.levels = levels);
        }
        FilterStop::TagAll => {
            model.dirty |= model.ui.set_trace_filter(|filter| filter.tags.clear());
        }
        FilterStop::Tag(tag) => {
            let tags = toggle_tag(&model.ui.trace_filter.tags, tag);
            model.dirty |= model.ui.set_trace_filter(|filter| filter.tags = tags);
        }
        FilterStop::Clear => clear(model),
        FilterStop::Show => {
            let all = !model.ui.trace_filter.show_requests;
            set_show(model, all);
        }
        FilterStop::Text => {}
    }
}

/// A press on a control: chips toggle and leave the keyboard where it is; the field
/// takes it, with the cursor where the click was.
pub fn press(model: &mut Model, stop: FilterStop, event: &Event) -> bool {
    match stop {
        FilterStop::Text => {
            model.focus = FILTERS;
            model.trace.filter_stop = FilterStop::Text;
            model.trace.text.focused = true;
            let _ = model.trace.text.handle(event);
            model.dirty = true;
        }
        stop => toggle(model, &stop),
    }
    true
}

/// One control on (or back) inside the part; false at its end, where Tab leaves it.
fn step(model: &mut Model, forward: bool) -> bool {
    let stops = stops(model);
    let Some(at) = stops.iter().position(|s| *s == model.trace.filter_stop) else {
        return false;
    };
    let next = if forward {
        at + 1
    } else {
        match at.checked_sub(1) {
            Some(next) => next,
            None => return false,
        }
    };
    match stops.get(next) {
        Some(stop) => {
            model.trace.filter_stop = stop.clone();
            model.dirty = true;
            true
        }
        None => false,
    }
}

/// What the field reported.
fn text_event(model: &mut Model, event: &Event) -> bool {
    match model.trace.text.handle(event) {
        Some(WidgetEvent::Changed) => {
            let value = model.trace.text.text().to_string();
            set_text(model, value);
            model.dirty = true;
            true
        }
        Some(WidgetEvent::Cancelled) => {
            // Esc: the text goes and the keyboard stays; in an empty field the Esc chain
            // goes on and takes it out.
            if model.ui.trace_filter.text.is_empty() {
                return false;
            }
            set_text(model, String::new());
            model.trace.text.set_text("");
            model.dirty = true;
            true
        }
        _ => {
            model.dirty = true;
            true
        }
    }
}

pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    sync(model);
    match key.code {
        KeyCode::BackTab => return step(model, false),
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => return step(model, false),
        KeyCode::Tab => return step(model, true),
        _ => {}
    }
    let stop = model.trace.filter_stop.clone();
    match stop {
        FilterStop::Text => {
            // The window's keys with Ctrl (Ctrl+F, Ctrl+K, Ctrl+Q) go on; the line's own
            // stay (start, end, word, line).
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            let editing = matches!(
                key.code,
                KeyCode::Char('a' | 'e' | 'w' | 'u' | 'h')
                    | KeyCode::Backspace
                    | KeyCode::Delete
                    | KeyCode::Left
                    | KeyCode::Right
            );
            if ctrl && !editing {
                return false;
            }
            text_event(model, event)
        }
        FilterStop::Show => match key.code {
            KeyCode::Left => {
                set_show(model, true);
                true
            }
            KeyCode::Right => {
                set_show(model, false);
                true
            }
            _ => false,
        },
        _ if is_activate(key) => {
            toggle(model, &stop);
            true
        }
        _ => false,
    }
}

pub fn handle_paste(model: &mut Model, text: &str) {
    sync(model);
    if typing(model) {
        let _ = text_event(model, &Event::Paste(text.to_string()));
    }
}
