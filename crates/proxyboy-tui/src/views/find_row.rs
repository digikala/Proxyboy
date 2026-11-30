//! `FindRow` of `crates/proxyboy-app/src/views/find_row.rs` (`src/components/FindRow.tsx`):
//! narrows the flow table by protocol, type and status, and by text in a field of the
//! list or anywhere inside the flows. Shown once asked for (Ctrl+F) or while one of its
//! filters is set; closing it drops those filters. Esc in its text field clears the text
//! and closes it (the `filter-text` step of the Esc chain); elsewhere in the row Esc goes
//! on along the chain.
//!
//! The row wraps as the app's `flex-wrap` does: the chips run on from line to line and
//! the text group (the checkbox, where to look, how to compare, the text, close) takes a
//! line of its own when it does not fit beside them. Every control is a stop of the Tab
//! order, in the app's order; Tab walks them and leaves the row after the last.
//!
//! The deep search (`useDeepSearch`) runs on the model's tick (`model/derived.rs`); the
//! row shows its state (`searching…`, `N found`) and its matches narrow the table
//! through `VisibleFlows`.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use proxyboy_logic::filters::{
    is_deep_field, ProtocolFilter, StatusFilter, TextField, TextOp, TypeFilter, DEEP_TEXT_FIELDS,
    PROTOCOL_FILTERS, STATUS_FILTERS, TEXT_FIELDS, TEXT_OPS, TYPE_FILTERS,
};

use super::tab_order;
use crate::actions::{self, Action};
use crate::model::frame::Target;
use crate::model::ui::{Ui, View};
use crate::model::{Focus, Model};
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field::{field, Field};
use crate::widgets::filter_chip::filter_chip;
use crate::widgets::select::{select, Select, SelectOption};
use crate::widgets::{click, cols, is_activate, width, WidgetEvent};

/// The `<optgroup>` of the field menu.
const DEEP_GROUP: &str = "Inside the flows";
/// Where the group's label sits in the field menu: a row that cannot be chosen.
const DEEP_GROUP_ROW: usize = TEXT_FIELDS.len();

/// The controls of the row, in the app's Tab order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FindStop {
    Protocol(ProtocolFilter),
    Type(TypeFilter),
    Status(StatusFilter),
    /// "Apply the text filter".
    Enabled,
    /// "Where to look".
    Field,
    /// "How to compare".
    Op,
    /// "Text to find".
    #[default]
    Text,
    /// "Clear the text", while there is text.
    Clear,
    /// "Close find (Esc)".
    Close,
}

/// What the row keeps between draws, in the model (`model.frame.find`): the text field
/// with its cursor, the two selects with their open lists, the control the keyboard is
/// on, and where each control was drawn.
#[derive(Debug)]
pub struct FindState {
    pub stop: FindStop,
    pub text: Field,
    pub field: Select,
    pub op: Select,
    hits: Vec<(Rect, FindStop)>,
}

impl Default for FindState {
    fn default() -> Self {
        Self {
            stop: FindStop::Text,
            text: field("").placeholder(placeholder(false)),
            field: select(field_options(), TextField::Url.id())
                .small(true)
                .label("Where to look"),
            op: select(ops_for(false), TextOp::Contains.id())
                .small(true)
                .label("How to compare"),
            hits: Vec::new(),
        }
    }
}

/// The field menu: the table's own fields, then the `Inside the flows` group.
fn field_options() -> Vec<SelectOption> {
    let option = |(field, label): &(TextField, &str)| SelectOption::new(field.id(), *label);
    TEXT_FIELDS
        .iter()
        .map(option)
        .chain(std::iter::once(SelectOption::new("", DEEP_GROUP)))
        .chain(DEEP_TEXT_FIELDS.iter().map(option))
        .collect()
}

fn field_of(id: &str) -> Option<TextField> {
    TEXT_FIELDS
        .iter()
        .chain(DEEP_TEXT_FIELDS.iter())
        .map(|(field, _)| *field)
        .find(|field| field.id() == id)
}

fn op_of(id: &str) -> Option<TextOp> {
    TEXT_OPS.iter().map(|(op, _)| *op).find(|op| op.id() == id)
}

/// Header and body searches run in the engine and only know "contains".
fn ops_for(deep: bool) -> Vec<SelectOption> {
    TEXT_OPS
        .iter()
        .filter(|(op, _)| !deep || matches!(op, TextOp::Contains | TextOp::NotContains))
        .map(|(op, label)| SelectOption::new(op.id(), *label))
        .collect()
}

/// `setField`: a deep field keeps the comparison only when the engine can do it.
pub fn op_for_field(field: TextField, op: TextOp) -> TextOp {
    let keep = !is_deep_field(field) || matches!(op, TextOp::Contains | TextOp::NotContains);
    if keep {
        op
    } else {
        TextOp::Contains
    }
}

fn placeholder(deep: bool) -> &'static str {
    if deep {
        "Text to find in the headers or bodies of every flow"
    } else {
        "Text"
    }
}

/// Whether the row is on screen: asked for, or holding a filter of its own.
pub fn shown(ui: &Ui) -> bool {
    let filter = &ui.filter;
    ui.find_open
        || filter.protocol != ProtocolFilter::All
        || !filter.types.is_empty()
        || !filter.statuses.is_empty()
}

/// Whether the keyboard is in one of the row's fields (the text, or a select: the app's
/// `Input` and `Select` contexts), where letters are typed and Esc first leaves.
pub fn typing(model: &Model) -> bool {
    model.focus == Focus::Find
        && matches!(
            model.frame.find.stop,
            FindStop::Text | FindStop::Field | FindStop::Op
        )
}

/// The row's stops now, in Tab order.
fn stops(model: &Model) -> Vec<FindStop> {
    let mut stops: Vec<FindStop> = PROTOCOL_FILTERS
        .iter()
        .map(|(p, _)| FindStop::Protocol(*p))
        .chain(TYPE_FILTERS.iter().map(|(t, _)| FindStop::Type(*t)))
        .chain(STATUS_FILTERS.iter().map(|s| FindStop::Status(*s)))
        .collect();
    stops.extend([
        FindStop::Enabled,
        FindStop::Field,
        FindStop::Op,
        FindStop::Text,
    ]);
    if !model.ui.filter.text.text.is_empty() {
        stops.push(FindStop::Clear);
    }
    stops.push(FindStop::Close);
    stops
}

/// The focus came to the row by Tab (or Shift+Tab): its first (or last) control.
pub fn entered(model: &mut Model, forward: bool) {
    if model.focus != Focus::Find {
        return;
    }
    let stops = stops(model);
    let stop = if forward { stops.first() } else { stops.last() };
    model.frame.find.stop = stop.copied().unwrap_or_default();
}

/// The controls show the store's filter, whoever set it (the `find` command, Esc).
fn sync(model: &mut Model) {
    let filter = &model.ui.filter.text;
    let deep = is_deep_field(filter.field);
    let state = &mut model.frame.find;
    if state.text.text() != filter.text {
        state.text.set_text(filter.text.clone());
    }
    state.text.placeholder = placeholder(deep).to_string();
    if state.field.value() != Some(filter.field.id()) {
        state.field.selected = state
            .field
            .options
            .iter()
            .enumerate()
            .position(|(row, o)| row != DEEP_GROUP_ROW && o.value == filter.field.id());
    }
    let ops = ops_for(deep);
    if state.op.options != ops {
        state.op.options = ops;
        state.op.selected = None;
        state.op.open = false;
    }
    if state.op.value() != Some(filter.op.id()) {
        state.op.selected = state
            .op
            .options
            .iter()
            .position(|o| o.value == filter.op.id());
    }
    // The clear button goes with the text.
    if state.stop == FindStop::Clear && filter.text.is_empty() {
        state.stop = FindStop::Text;
    }
    let on = model.focus == Focus::Find;
    state.text.focused = on && state.stop == FindStop::Text;
    state.field.focused = on && state.stop == FindStop::Field;
    state.op.focused = on && state.stop == FindStop::Op;
}

// ---------------------------------------------------------------------------- layout

/// Room around the row (`px-3.5`) and between its controls (`gap-1.5`).
const PAD: u16 = 1;
const GAP: u16 = 1;
/// The selects' widths: their longest label, padding and the caret.
const FIELD_W: u16 = 19;
const OP_W: u16 = 16;
/// The text field's narrowest (the group's `min-w-[360px]`).
const TEXT_MIN: u16 = 12;
/// The checkbox and the close button.
const BOX_W: u16 = 3;
/// The text group at its narrowest: divider, checkbox, the two selects, text, close.
const GROUP_MIN: u16 = 1 + GAP + BOX_W + GAP + FIELD_W + GAP + OP_W + GAP + TEXT_MIN + GAP + BOX_W;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Chip(FindStop),
    Divider,
    Group,
}

fn chip_label(stop: FindStop) -> &'static str {
    match stop {
        FindStop::Protocol(p) => PROTOCOL_FILTERS
            .iter()
            .find(|(q, _)| *q == p)
            .map_or("", |(_, l)| l),
        FindStop::Type(t) => TYPE_FILTERS
            .iter()
            .find(|(u, _)| *u == t)
            .map_or("", |(_, l)| l),
        FindStop::Status(s) => s.id(),
        _ => "",
    }
}

fn items() -> Vec<Item> {
    let mut items: Vec<Item> = PROTOCOL_FILTERS
        .iter()
        .map(|(p, _)| Item::Chip(FindStop::Protocol(*p)))
        .collect();
    items.push(Item::Divider);
    items.extend(
        TYPE_FILTERS
            .iter()
            .map(|(t, _)| Item::Chip(FindStop::Type(*t))),
    );
    items.push(Item::Divider);
    items.extend(
        STATUS_FILTERS
            .iter()
            .map(|s| Item::Chip(FindStop::Status(*s))),
    );
    items.push(Item::Group);
    items
}

fn item_width(item: Item) -> u16 {
    match item {
        Item::Chip(stop) => (2 + width(chip_label(stop))) as u16,
        Item::Divider => 1,
        Item::Group => GROUP_MIN,
    }
}

/// Where each item goes in a row `columns` wide: its line and its columns. The text
/// group grows to the end of its line (`flex-1`).
fn layout(columns: u16) -> Vec<(Item, u16, u16, u16)> {
    let right = columns.saturating_sub(PAD);
    let mut placed = Vec::new();
    let (mut x, mut line) = (PAD, 0u16);
    let mut first = true;
    for item in items() {
        let w = item_width(item);
        let start = if first { x } else { x + GAP };
        if !first && start + w > right {
            line += 1;
            x = PAD;
        } else {
            x = start;
        }
        let w = if item == Item::Group {
            right.saturating_sub(x)
        } else {
            w
        };
        placed.push((item, line, x, w));
        x += w;
        first = false;
    }
    placed
}

/// The rows the row takes at `columns`; none while it is hidden.
pub fn height(model: &Model, columns: u16) -> u16 {
    if !shown(&model.ui) {
        return 0;
    }
    layout(columns).last().map_or(1, |(_, line, _, _)| line + 1)
}

// ---------------------------------------------------------------------------- drawing

fn active(ui: &Ui, stop: FindStop) -> bool {
    let filter = &ui.filter;
    let nothing_else = filter.types.is_empty() && filter.statuses.is_empty();
    match stop {
        FindStop::Protocol(p) => filter.protocol == p && (p != ProtocolFilter::All || nothing_else),
        FindStop::Type(t) => filter.types.contains(&t),
        FindStop::Status(s) => filter.statuses.contains(&s),
        _ => false,
    }
}

/// The deep search's state, shown at the end of the text while it applies: `searching…`
/// or `N found`.
pub fn found(ui: &Ui) -> Option<String> {
    let text = &ui.filter.text;
    let deep_active = is_deep_field(text.field) && text.enabled && !text.text.trim().is_empty();
    if !deep_active {
        return None;
    }
    Some(if ui.deep_searching {
        "searching…".to_string()
    } else {
        format!(
            "{} found",
            ui.deep_matches.as_ref().map_or(0, |matches| matches.len())
        )
    })
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    sync(model);
    f.render_widget(Block::new().style(theme.page()), area);
    model.frame.hit.push(area, Target::Region(Focus::Find));
    let focus = model.focus == Focus::Find;
    let mut hits = Vec::new();
    for (item, line, x, w) in layout(area.width) {
        let y = area.y + line;
        if y >= area.bottom() {
            break;
        }
        let rect = cols(Rect::new(area.x, y, area.width, 1), x, w);
        match item {
            Item::Chip(stop) => {
                let chip = filter_chip(active(&model.ui, stop), chip_label(stop))
                    .focused(focus && model.frame.find.stop == stop);
                chip.draw(f, rect, theme);
                hits.push((rect, stop));
            }
            Item::Divider => divider(f, rect, theme),
            Item::Group => group(f, rect, model, theme, &mut hits),
        }
    }
    model.frame.find.hits = hits;
}

/// `mx-0.5 h-3.5 w-px bg-strong`.
fn divider(f: &mut Frame, rect: Rect, theme: &Theme) {
    f.render_widget(
        Paragraph::new(Span::styled("│", Style::new().fg(theme.strong))),
        rect,
    );
}

/// The text group: divider, checkbox, where to look, how to compare, the text with what
/// the deep search found and the clear button, and close.
fn group(
    f: &mut Frame,
    rect: Rect,
    model: &mut Model,
    theme: &Theme,
    hits: &mut Vec<(Rect, FindStop)>,
) {
    let focus = model.focus == Focus::Find;
    let stop = model.frame.find.stop;
    let mut x = 0;
    let next = |x: &mut u16, w: u16| {
        let r = cols(rect, *x, w);
        *x += w + GAP;
        r
    };
    divider(f, next(&mut x, 1), theme);
    let enabled_rect = next(&mut x, BOX_W);
    checkbox(model.ui.filter.text.enabled, "")
        .focused(focus && stop == FindStop::Enabled)
        .draw(f, enabled_rect, theme);
    hits.push((enabled_rect, FindStop::Enabled));
    let field_rect = next(&mut x, FIELD_W);
    model.frame.find.field.draw(f, field_rect, theme);
    hits.push((field_rect, FindStop::Field));
    let op_rect = next(&mut x, OP_W);
    model.frame.find.op.draw(f, op_rect, theme);
    hits.push((op_rect, FindStop::Op));
    let text_w = rect.width.saturating_sub(x + BOX_W + GAP);
    let text_rect = next(&mut x, text_w);
    let close_rect = next(&mut x, BOX_W);

    // The suffix inside the text field: what was found, then the clear button.
    let found = found(&model.ui);
    let has_text = !model.ui.filter.text.text.is_empty();
    let found_w = found.as_deref().map_or(0, |s| width(s) as u16 + 1);
    let clear_w = if has_text { 2 } else { 0 };
    let suffix_w = (found_w + clear_w).min(text_rect.width.saturating_sub(TEXT_MIN / 2));
    let input_rect = Rect {
        width: text_rect.width - suffix_w,
        ..text_rect
    };
    model.frame.find.text.draw(f, input_rect, theme);
    hits.push((input_rect, FindStop::Text));
    if suffix_w > 0 {
        let suffix = Rect {
            x: input_rect.right(),
            width: suffix_w,
            ..text_rect
        };
        let mut spans = Vec::new();
        if let Some(found) = &found {
            spans.push(Span::styled(found.clone(), theme.dim_text()));
            spans.push(Span::raw(" "));
        }
        if has_text {
            let style = if focus && stop == FindStop::Clear {
                super::focused(theme.text(), theme)
            } else {
                theme.dim_text()
            };
            spans.push(Span::styled("✗", style));
            spans.push(Span::raw(" "));
            let at = suffix.right().saturating_sub(2);
            hits.push((Rect::new(at, suffix.y, 1, 1), FindStop::Clear));
        }
        f.render_widget(
            Paragraph::new(Line::from(spans).right_aligned()).style(theme.field_style()),
            suffix,
        );
    }
    let close = super::bracketed(
        "✗",
        theme.dim_text(),
        focus && stop == FindStop::Close,
        theme,
    );
    f.render_widget(Paragraph::new(Line::from(close)), close_rect);
    hits.push((close_rect, FindStop::Close));
}

/// The open list of a select, drawn after everything else.
pub fn draw_popups(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    if model.ui.view != View::Capture || !shown(&model.ui) {
        return;
    }
    model.frame.find.field.draw_popup(f, area, theme);
    model.frame.find.op.draw_popup(f, area, theme);
}

// ----------------------------------------------------------------------------- events

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Field,
    Op,
}

fn select_mut(model: &mut Model, which: Which) -> &mut Select {
    match which {
        Which::Field => &mut model.frame.find.field,
        Which::Op => &mut model.frame.find.op,
    }
}

fn open_select(model: &Model) -> Option<Which> {
    if model.frame.find.field.open {
        Some(Which::Field)
    } else if model.frame.find.op.open {
        Some(Which::Op)
    } else {
        None
    }
}

/// An event for a select; true when it took it.
fn select_event(model: &mut Model, which: Which, event: &Event) -> bool {
    let was_open = select_mut(model, which).open;
    match select_mut(model, which).handle(event) {
        Some(WidgetEvent::Selected(i)) => {
            choose(model, which, i);
            true
        }
        Some(WidgetEvent::Pressed) => {
            model.focus = Focus::Find;
            model.frame.find.stop = match which {
                Which::Field => FindStop::Field,
                Which::Op => FindStop::Op,
            };
            model.dirty = true;
            true
        }
        Some(_) => {
            model.dirty = true;
            true
        }
        None => {
            model.dirty |= was_open;
            was_open
        }
    }
}

/// `SelectEvent::Confirm` of either select.
fn choose(model: &mut Model, which: Which, i: usize) {
    model.dirty = true;
    match which {
        Which::Field => {
            let value = model
                .frame
                .find
                .field
                .options
                .get(i)
                .map(|o| o.value.clone());
            let Some(field) = value.as_deref().and_then(field_of) else {
                // The group's label cannot be chosen: the list stays open on it.
                let s = &mut model.frame.find.field;
                s.selected = s
                    .options
                    .iter()
                    .position(|o| Some(o.value.as_str()) == Some(model.ui.filter.text.field.id()));
                s.open = true;
                s.highlighted = i;
                return;
            };
            model.dirty |= model.ui.set_text_filter(|filter| {
                filter.op = op_for_field(field, filter.op);
                filter.field = field;
            });
        }
        Which::Op => {
            let value = model.frame.find.op.options.get(i).map(|o| o.value.clone());
            if let Some(op) = value.as_deref().and_then(op_of) {
                model.dirty |= model.ui.set_text_filter(|filter| filter.op = op);
            }
        }
    }
}

fn toggle(model: &mut Model, stop: FindStop) {
    model.dirty |= match stop {
        FindStop::Protocol(p) => model.ui.set_protocol(p),
        FindStop::Type(t) => model.ui.toggle_type(t),
        FindStop::Status(s) => model.ui.toggle_status(s),
        FindStop::Enabled => {
            let on = !model.ui.filter.text.enabled;
            model.ui.set_text_filter(|filter| filter.enabled = on)
        }
        _ => false,
    };
}

/// The clear button: the text goes, and the keyboard with it to the window.
fn clear(model: &mut Model) {
    model.dirty |= model.ui.set_text_filter(|filter| filter.text.clear());
    model.focus = tab_order::home(model.ui.view);
    model.dirty = true;
}

/// `FindRow::close`: the row goes, and takes the keyboard out of it when it held it.
fn close(model: &mut Model) {
    if model.focus == Focus::Find {
        model.focus = tab_order::home(model.ui.view);
    }
    model.dirty |= model.ui.close_find();
    model.dirty = true;
}

/// `FindRow::back`: Esc in the text field. The text goes, then the row.
fn back(model: &mut Model) {
    model.dirty |= model.ui.set_text_filter(|filter| filter.text.clear());
    close(model);
}

/// What the text field reported.
fn text_event(model: &mut Model, event: &Event) -> bool {
    match model.frame.find.text.handle(event) {
        Some(WidgetEvent::Changed) => {
            let value = model.frame.find.text.text().to_string();
            model.dirty |= model.ui.set_text_filter(|filter| {
                filter.text = value;
                filter.enabled = true;
            });
            true
        }
        Some(WidgetEvent::Cancelled) => {
            back(model);
            true
        }
        Some(_) => {
            model.dirty = true;
            true
        }
        // Cursor keys: the field's, even when nothing changed.
        None => {
            model.dirty = true;
            true
        }
    }
}

/// One stop on (or back) inside the row; false at its end, where Tab leaves the row.
fn step(model: &mut Model, forward: bool) -> bool {
    let stops = stops(model);
    let Some(at) = stops.iter().position(|s| *s == model.frame.find.stop) else {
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
            model.frame.find.stop = *stop;
            model.dirty = true;
            true
        }
        None => false,
    }
}

/// A key while the row has the focus; true when the row took it.
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    if actions::is(Action::Quit, key) {
        return false;
    }
    sync(model);
    // An open list owns the keys.
    if let Some(which) = open_select(model) {
        let _ = select_event(model, which, event);
        return true;
    }
    match key.code {
        KeyCode::BackTab => return step(model, false),
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => return step(model, false),
        KeyCode::Tab => return step(model, true),
        _ => {}
    }
    let stop = model.frame.find.stop;
    match stop {
        FindStop::Text => {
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
        FindStop::Field => select_event(model, Which::Field, event),
        FindStop::Op => select_event(model, Which::Op, event),
        FindStop::Clear if is_activate(key) => {
            clear(model);
            true
        }
        FindStop::Close if is_activate(key) => {
            close(model);
            true
        }
        _ if is_activate(key) => {
            toggle(model, stop);
            true
        }
        _ => false,
    }
}

/// A bracketed paste into the text field.
pub fn handle_paste(model: &mut Model, text: &str) {
    sync(model);
    if model.focus == Focus::Find && model.frame.find.stop == FindStop::Text {
        let _ = text_event(model, &Event::Paste(text.to_string()));
    }
}

/// The mouse over the row: an open list first, then a click on a control. True when the
/// row took it.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) -> bool {
    if model.ui.view != View::Capture || !shown(&model.ui) {
        return false;
    }
    sync(model);
    if let Some(which) = open_select(model) {
        if matches!(mouse.kind, MouseEventKind::Down(_)) {
            let _ = select_event(model, which, event);
            return true;
        }
        return false;
    }
    let Some(at) = click(event) else {
        return false;
    };
    let Some(stop) = hit(model, at) else {
        return false;
    };
    match stop {
        FindStop::Text => {
            let was = model.focus == Focus::Find && model.frame.find.stop == FindStop::Text;
            model.focus = Focus::Find;
            model.frame.find.stop = FindStop::Text;
            model.frame.find.text.focused = true;
            if was {
                let _ = model.frame.find.text.handle(event);
            }
            model.dirty = true;
        }
        FindStop::Field => {
            let _ = select_event(model, Which::Field, event);
        }
        FindStop::Op => {
            let _ = select_event(model, Which::Op, event);
        }
        FindStop::Clear => clear(model),
        FindStop::Close => close(model),
        // A chip and the checkbox are pressed without taking the keyboard.
        _ => toggle(model, stop),
    }
    true
}

fn hit(model: &Model, at: Position) -> Option<FindStop> {
    model
        .frame
        .find
        .hits
        .iter()
        .rev()
        .find(|(rect, _)| rect.contains(at))
        .map(|(_, stop)| *stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use crate::msg::{HostRequest, HostResult, Msg};
    use crate::views::{frame, test};
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use proxyboy_core::flow::SearchScope;

    fn shot(model: &mut Model) -> String {
        let (w, h) = model.size;
        let t = theme();
        render(w, h, |f| frame::draw(f, model, &t))
    }

    fn send(model: &mut Model, event: Event) {
        model.update(Msg::Term(event));
    }

    fn key(model: &mut Model, code: KeyCode) {
        send(model, press(code));
    }

    fn ctrl(model: &mut Model, c: char) {
        send(model, press_with(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    fn typed(model: &mut Model, text: &str) {
        for c in text.chars() {
            key(model, KeyCode::Char(c));
        }
    }

    /// The mock's first flow and two of a shop.
    fn with_flows(width: u16, height: u16) -> Model {
        let mut model = test::model(width, height);
        model.update(Msg::Flows(vec![proxyboy_core::flow::FlowEvent::Upsert {
            flows: vec![
                flow(2, "api.shop.test", "https", Some(200)),
                flow(3, "cdn.shop.test", "https", Some(404)),
            ],
        }]));
        model
    }

    fn rows(model: &mut Model) -> usize {
        let _ = model.visible.refresh(&model.flows, &model.ui);
        model.visible.ids().len()
    }

    /// Ctrl+F, `cart` typed, the 4xx chip on.
    fn open_with_text_and_a_chip(width: u16, height: u16) -> Model {
        let mut model = test::model(width, height);
        let _ = shot(&mut model);
        ctrl(&mut model, 'f');
        typed(&mut model, "cart");
        let _ = model.ui.toggle_status(StatusFilter::S4xx);
        model
    }

    #[test]
    fn open_with_text_and_a_chip_at_80x24() {
        let mut model = open_with_text_and_a_chip(80, 24);
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn open_with_text_and_a_chip_at_120x40() {
        let mut model = open_with_text_and_a_chip(120, 40);
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn open_with_text_and_a_chip_at_200x60() {
        let mut model = open_with_text_and_a_chip(200, 60);
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn the_row_wraps_to_the_width() {
        let mut open = test::model(80, 24);
        assert_eq!(height(&open, 80), 0);
        let _ = open.ui.set_find_open(true);
        assert_eq!(height(&open, 80), 3);
        assert_eq!(height(&open, 120), 2);
        assert_eq!(height(&open, 200), 1);
        // A filter of its own keeps it on screen after the row was closed.
        let _ = open.ui.close_find();
        let _ = open.ui.toggle_type(TypeFilter::Json);
        assert!(shown(&open.ui));
    }

    #[test]
    fn typing_filters_the_table_live() {
        let mut model = with_flows(120, 40);
        assert_eq!(rows(&mut model), 3);
        ctrl(&mut model, 'f');
        assert_eq!(model.focus, Focus::Find);
        assert_eq!(model.frame.find.stop, FindStop::Text);
        typed(&mut model, "shop.test");
        assert_eq!(model.ui.filter.text.text, "shop.test");
        assert!(model.ui.filter.text.enabled);
        assert_eq!(rows(&mut model), 2);
        // The line's editing keys stay in the field; Ctrl+K goes to the window.
        key(&mut model, KeyCode::Backspace);
        assert_eq!(model.ui.filter.text.text, "shop.tes");
        send(&mut model, Event::Paste("t/x".into()));
        assert_eq!(model.ui.filter.text.text, "shop.test/x");
        assert_eq!(rows(&mut model), 0);
        send(
            &mut model,
            press_with(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        assert_eq!(rows(&mut model), 3);
        typed(&mut model, "cart");
        ctrl(&mut model, 'k');
        assert!(model.ui.command_open);
        ctrl(&mut model, 'k');
        assert_eq!(model.focus, Focus::Find);
        // A letter that is a key elsewhere (`j`, Space) is typed.
        typed(&mut model, " j");
        assert_eq!(model.ui.filter.text.text, "cart j");
        // The 4xx chip narrows what the text left.
        let _ = model.ui.toggle_status(StatusFilter::S4xx);
        send(
            &mut model,
            press_with(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        assert_eq!(rows(&mut model), 1);
    }

    #[test]
    fn chips_toggle_by_keys_and_by_clicks() {
        let mut model = test::model(200, 60);
        ctrl(&mut model, 'f');
        let _ = shot(&mut model);
        // Back from the text: the op, the field, the checkbox, then the last chip.
        for _ in 0..4 {
            send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        }
        assert_eq!(model.frame.find.stop, FindStop::Status(StatusFilter::S5xx));
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.ui.filter.statuses, [StatusFilter::S5xx]);
        key(&mut model, KeyCode::Char(' '));
        assert!(model.ui.filter.statuses.is_empty());
        send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.ui.filter.statuses, [StatusFilter::S4xx]);

        // A click toggles a chip and leaves the keyboard where it was.
        let _ = shot(&mut model);
        let at = |model: &Model, stop| {
            model
                .frame
                .find
                .hits
                .iter()
                .find(|(_, s)| *s == stop)
                .map(|(r, _)| *r)
                .unwrap()
        };
        let json = at(&model, FindStop::Type(TypeFilter::Json));
        send(&mut model, click_at(json.x + 1, json.y));
        assert_eq!(model.ui.filter.types, [TypeFilter::Json]);
        assert_eq!(model.frame.find.stop, FindStop::Status(StatusFilter::S4xx));
        // All drops the types and statuses.
        let all = at(&model, FindStop::Protocol(ProtocolFilter::All));
        send(&mut model, click_at(all.x + 1, all.y));
        assert!(model.ui.filter.types.is_empty() && model.ui.filter.statuses.is_empty());
        // The checkbox switches the text filter off and on.
        let enabled = at(&model, FindStop::Enabled);
        send(&mut model, click_at(enabled.x + 1, enabled.y));
        assert!(!model.ui.filter.text.enabled);
        // A click in the text field takes the keyboard there.
        let text = at(&model, FindStop::Text);
        send(&mut model, click_at(text.x + 2, text.y));
        assert_eq!(model.frame.find.stop, FindStop::Text);
        // Tab off the end leaves the row for the next stop of the window.
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.frame.find.stop, FindStop::Close);
        key(&mut model, KeyCode::Tab);
        assert_ne!(model.focus, Focus::Find);
    }

    #[test]
    fn esc_in_the_text_clears_and_closes_elsewhere_it_goes_on() {
        let mut model = test::model(120, 40);
        let _ = model.ui.select([1], Some(1));
        ctrl(&mut model, 'f');
        typed(&mut model, "api");
        let _ = model.ui.toggle_status(StatusFilter::S4xx);
        // In a select Esc leaves the field and nothing else.
        send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        assert_eq!(model.frame.find.stop, FindStop::Field);
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.focus, Focus::Flows);
        assert!(model.ui.find_open);
        assert_eq!(model.ui.selected(), [1]);
        // In the text: the text goes, then the row with its filters, in one step.
        ctrl(&mut model, 'f');
        key(&mut model, KeyCode::Esc);
        assert!(!model.ui.find_open);
        assert!(model.ui.filter.text.text.is_empty());
        assert!(model.ui.filter.statuses.is_empty());
        assert_eq!(model.focus, Focus::Flows);
        assert_eq!(model.ui.selected(), [1]);
        // On a chip Esc is the window's: the selection goes, the row stays.
        ctrl(&mut model, 'f');
        for _ in 0..4 {
            send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        }
        assert_eq!(model.frame.find.stop, FindStop::Status(StatusFilter::S5xx));
        key(&mut model, KeyCode::Esc);
        assert!(model.ui.find_open);
        assert_eq!(model.focus, Focus::Find);
        assert!(model.ui.selected().is_empty());
    }

    #[test]
    fn the_clear_and_close_buttons() {
        let mut model = test::model(120, 40);
        ctrl(&mut model, 'f');
        typed(&mut model, "api");
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.frame.find.stop, FindStop::Clear);
        key(&mut model, KeyCode::Enter);
        assert!(model.ui.filter.text.text.is_empty());
        assert!(model.ui.find_open);
        assert_eq!(model.focus, Focus::Flows);
        // Close keeps the text but drops the chips' filters.
        ctrl(&mut model, 'f');
        typed(&mut model, "x");
        let _ = model.ui.toggle_type(TypeFilter::Json);
        key(&mut model, KeyCode::Tab);
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.frame.find.stop, FindStop::Close);
        key(&mut model, KeyCode::Enter);
        assert!(!model.ui.find_open && model.ui.filter.types.is_empty());
        assert_eq!(model.ui.filter.text.text, "x");
        assert_eq!(model.focus, Focus::Flows);
    }

    #[test]
    fn a_deep_search_is_asked_for_after_the_typing_pause_and_not_before() {
        let mut model = with_flows(120, 40);
        ctrl(&mut model, 'f');
        // Where to look: Anywhere, the first field inside the flows.
        send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        send(&mut model, press_with(KeyCode::Tab, KeyModifiers::SHIFT));
        key(&mut model, KeyCode::Enter);
        assert!(model.frame.find.field.open);
        // The group's label cannot be chosen.
        for _ in 0..DEEP_GROUP_ROW {
            key(&mut model, KeyCode::Down);
        }
        key(&mut model, KeyCode::Enter);
        assert!(model.frame.find.field.open);
        assert_eq!(model.ui.filter.text.field, TextField::Url);
        key(&mut model, KeyCode::Down);
        key(&mut model, KeyCode::Enter);
        assert!(!model.frame.find.field.open);
        assert_eq!(model.ui.filter.text.field, TextField::Any);
        sync(&mut model);
        assert_eq!(model.frame.find.text.placeholder, placeholder(true));
        // How to compare offers what the engine can do.
        assert_eq!(model.frame.find.op.options.len(), 2);
        let _ = model.take_requests();

        // Typing restarts the wait; nothing is sent while the keys come.
        key(&mut model, KeyCode::Tab);
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.frame.find.stop, FindStop::Text);
        typed(&mut model, "tok");
        model.update(Msg::Tick);
        model.update(Msg::Tick);
        typed(&mut model, "en");
        assert!(model.take_requests().is_empty());
        assert_eq!(found(&model.ui).as_deref(), Some("searching…"));
        model.update(Msg::Tick);
        model.update(Msg::Tick);
        assert!(model.take_requests().is_empty());
        model.update(Msg::Tick);
        let asked = model.take_requests();
        assert!(matches!(
            asked.as_slice(),
            [HostRequest::Search { query, scope: SearchScope::Any }] if query == "token"
        ));
        model.update(Msg::Host(HostResult::Search {
            query: "token".into(),
            scope: SearchScope::Any,
            result: Ok(vec![1, 2]),
        }));
        assert_eq!(found(&model.ui).as_deref(), Some("2 found"));
        assert_eq!(rows(&mut model), 2);
        let out = shot(&mut model);
        assert!(out.contains("2 found"), "{out}");
    }

    #[test]
    fn a_deep_field_keeps_only_what_the_engine_can_compare() {
        assert_eq!(
            op_for_field(TextField::RequestBody, TextOp::Regex),
            TextOp::Contains
        );
        assert_eq!(
            op_for_field(TextField::RequestBody, TextOp::NotContains),
            TextOp::NotContains
        );
        assert_eq!(op_for_field(TextField::Host, TextOp::Regex), TextOp::Regex);
        let deep: Vec<_> = ops_for(true).into_iter().map(|o| o.label).collect();
        assert_eq!(deep, ["Contains", "Not contains"]);
        assert_eq!(ops_for(false).len(), 6);
        for (field, _) in TEXT_FIELDS.iter().chain(DEEP_TEXT_FIELDS.iter()) {
            assert_eq!(field_of(field.id()), Some(*field));
        }
    }
}
