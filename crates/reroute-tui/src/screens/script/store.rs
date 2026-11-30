//! The Store panel of the Scripting screen (0.1.1, `.claude/store-plan` WP4): the keys
//! scripts keep with `reroute.store`, each with its value on one line, when it was
//! written and when it expires. The values read as `reroute_logic::store_parts` writes
//! them, as in the window's panel.
//!
//! The panel is the screen's, beside the rule scaffold rather than inside it: it shows
//! with no script at all, and for whichever script is shown. From 140 columns it is a
//! column at the right of the screen; under that it takes the bottom of the screen. The
//! scaffold draws in what is left. `store` in the command bar opens it with the keyboard
//! in it; Esc closes it again, one step back, before a second Esc leaves the screen.
//!
//! Keys on the list: Up/Down and `j k g G ^d ^u` move, Enter edits the value in the
//! multi-line editor, `d` or Delete deletes the key at once (as the rule screens delete),
//! `C` clears every key at once, as the window's Clear all does, and a toast says how
//! many went. In the editor Ctrl+S saves the value when it is JSON (the editor's status
//! line says why not, or why the store refused it) and Esc leaves it without saving.
//!
//! The list follows the store's change signal (`HostResult::KvChanged`) while it is on
//! screen, and is asked for again when it comes back on screen after a change.

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use reroute_logic::store_parts::{
    edit_text, expires_in, key_count, parse_value, short_value, updated_ago, VALUE_CHARS,
};

use crate::actions::Action;
use crate::model::frame::Target;
use crate::model::store::{StoreEdit, StoreHit};
use crate::model::ui::{RuleToolView, View};
use crate::model::{Focus, Model, ScreenPart};
use crate::msg::{HostRequest, HostResult};
use crate::theme::Theme;
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::editor::Editor;
use crate::widgets::reveal::nearest;
use crate::widgets::{empty_state, fit, truncate, width, WidgetEvent};

/// The panel's focus: one stop, the list or the editor while a value is edited.
pub const FOCUS: Focus = Focus::Screen(ScreenPart::Store);

pub const EMPTY: &str = "Nothing stored yet. Scripts write here with reroute.store.set(…).";
const TITLE: &str = "Store";

/// From this many columns the panel stands beside the scaffold (the flow table's full
/// breakpoint, D6); under it, the panel takes the bottom.
const BESIDE_FROM: u16 = 140;

/// The columns' widths: "59 min ago", "in <1 min".
const UPDATED_W: usize = 10;
const EXPIRES_W: usize = 9;
const GAP: usize = 2;

/// Rows for the half-page moves.
const HALF: usize = 5;

/// The status bar's keys while the list has the focus and while a value is edited.
const LIST_HINTS: &[Action] = &[
    Action::ToggleCommandBar,
    Action::StoreEdit,
    Action::StoreDelete,
    Action::StoreClear,
    Action::Back,
];
const EDIT_HINTS: &[Action] = &[Action::ToggleCommandBar, Action::Save, Action::Back];

/// Whether the panel is on screen.
pub fn shown(model: &Model) -> bool {
    model.store.open && model.ui.view == View::Rule(RuleToolView::Script)
}

fn has_focus(model: &Model) -> bool {
    shown(model) && model.focus == FOCUS
}

// ------------------------------------------------------------------------ the model

/// `store` and `store <key>`: the panel with the keyboard in it, at the key once it is
/// listed. The Scripting screen is opened by the caller.
pub fn open(model: &mut Model, key: Option<String>) {
    let store = &mut model.store;
    store.open = true;
    store.stale = true;
    store.reveal = true;
    if key.is_some() {
        store.want = key;
    }
    model.focus = FOCUS;
    model.dirty = true;
}

/// Esc on the list: the panel goes, the keyboard back to the rules.
pub fn close(model: &mut Model) {
    let store = &mut model.store;
    store.open = false;
    store.edit = None;
    if model.focus == FOCUS {
        model.focus = Focus::Screen(ScreenPart::RuleList);
    }
    model.dirty = true;
}

/// `store clear`, `C` or Clear all: every key goes at once, as in the window, which asks
/// no question either; the host's `KvCleared` answer brings the toast.
pub fn clear(model: &mut Model) {
    model.requests.push(HostRequest::KvClear);
    let store = &mut model.store;
    if store.entries.is_some() {
        store.entries = Some(Vec::new());
        store.version += 1;
    }
    store.cursor = 0;
    store.offset = 0;
    store.edit = None;
    model.dirty = true;
}

/// After every message: the list is asked for while the panel is on screen, or the
/// command bar is open (its `store <key>` suggests keys, its verb row counts them), and
/// there is none yet or the store changed since.
pub fn refresh(model: &mut Model) {
    let on_screen = shown(model) || model.ui.command_open;
    let store = &mut model.store;
    if on_screen && (store.entries.is_none() || store.stale) && !store.asking {
        store.asking = true;
        store.stale = false;
        model.requests.push(HostRequest::KvList);
    }
}

/// The host's answers for the panel, before the model applies them.
pub fn answered(model: &mut Model, result: &HostResult) {
    let ticks = model.ticks;
    let store = &mut model.store;
    match result {
        HostResult::KvEntries { entries, now } => {
            store.asking = false;
            store.take(entries.clone(), *now, ticks);
            store.reveal = true;
            model.dirty = true;
        }
        HostResult::KvChanged => store.stale = true,
        HostResult::KvCleared(count) => model.toast(cleared_message(*count)),
        HostResult::KvSaved { key, result } => {
            let Some(edit) = store.edit.as_mut().filter(|e| e.key == *key && e.saving) else {
                return;
            };
            match result {
                Ok(()) => {
                    store.edit = None;
                    store.want = Some(key.clone());
                    // The change signal lists it; ask in case it is the same value.
                    store.stale = true;
                }
                Err(error) => {
                    edit.saving = false;
                    edit.error = Some(error.clone());
                }
            }
            model.dirty = true;
        }
        _ => {}
    }
}

/// What the toast says after clearing: the window's words.
fn cleared_message(count: usize) -> String {
    if count == 0 {
        "The store is already empty".to_string()
    } else {
        format!("Cleared {} from the store", key_count(count))
    }
}

/// "12 keys", for the status bar while the panel is open.
pub fn status(model: &Model) -> Option<String> {
    shown(model).then(|| key_count(model.store.len()))
}

/// The panel's stop, after the scaffold's.
pub fn stops(model: &Model, stops: &mut Vec<Focus>) {
    if shown(model) {
        stops.push(FOCUS);
    }
}

/// Whether the keyboard types into the panel's editor.
pub fn typing(model: &Model) -> bool {
    has_focus(model) && model.store.edit.is_some()
}

/// The status bar's keys while the panel has the focus; None leaves the view's.
pub fn hints(model: &Model) -> Option<&'static [Action]> {
    if !has_focus(model) {
        return None;
    }
    Some(if model.store.edit.is_some() {
        EDIT_HINTS
    } else {
        LIST_HINTS
    })
}

/// What Esc does here, for its hint.
pub fn back_does(model: &Model) -> Option<&'static str> {
    if !has_focus(model) {
        return None;
    }
    Some(if model.store.edit.is_some() {
        "cancel"
    } else {
        "close"
    })
}

/// Esc, from the window's table (the list's own keys did not take it): one step back.
/// False when the panel has no step to take.
pub fn back(model: &mut Model) -> bool {
    if !has_focus(model) {
        return false;
    }
    if model.store.edit.is_some() {
        model.store.edit = None;
    } else {
        close(model);
    }
    model.dirty = true;
    true
}

/// Enter: the value of the key the keyboard is on, in the editor.
pub fn edit_current(model: &mut Model) {
    let store = &mut model.store;
    let Some(entry) = store.current() else {
        return;
    };
    let text = edit_text(&entry.value);
    let mut editor = Editor::new(&text);
    editor.focused = true;
    store.edit = Some(StoreEdit {
        key: entry.key.clone(),
        editor,
        original: text,
        error: None,
        saving: false,
    });
    model.focus = FOCUS;
    model.dirty = true;
}

/// `d` or Delete: the key goes at once.
pub fn delete_current(model: &mut Model) {
    let store = &mut model.store;
    let Some(key) = store.current().map(|entry| entry.key.clone()) else {
        return;
    };
    if let Some(entries) = store.entries.as_mut() {
        entries.retain(|entry| entry.key != key);
        store.version += 1;
    }
    let len = store.len();
    store.move_to(store.cursor.min(len.saturating_sub(1)));
    store.reveal = true;
    model.requests.push(HostRequest::KvDelete(key));
    model.dirty = true;
}

/// `C` or Clear all: every key goes at once, and the keyboard is on the panel.
pub fn clear_all(model: &mut Model) {
    model.focus = FOCUS;
    clear(model);
}

/// Ctrl+S in the editor, or its Save: the value goes to the store when it is JSON. True
/// when there was a value being edited.
pub fn save(model: &mut Model) -> bool {
    if !has_focus(model) {
        return false;
    }
    let Some(edit) = model.store.edit.as_mut() else {
        return false;
    };
    if edit.saving {
        return true;
    }
    match parse_value(&edit.editor.text()) {
        Ok(value) => {
            edit.error = None;
            edit.saving = true;
            model.requests.push(HostRequest::KvSet {
                key: edit.key.clone(),
                value,
            });
        }
        Err(error) => edit.error = Some(error),
    }
    model.dirty = true;
    true
}

/// An action of the table, from its key or its hint in the status bar.
pub fn run(model: &mut Model, action: Action) {
    if !shown(model) {
        return;
    }
    match action {
        Action::StoreEdit => edit_current(model),
        Action::StoreDelete => delete_current(model),
        Action::StoreClear => clear_all(model),
        _ => {}
    }
}

// ----------------------------------------------------------------------------- layout

/// Where the scaffold draws, where the panel draws, and the line between them.
pub fn split(area: Rect) -> (Rect, Rect, Rect) {
    if area.width >= BESIDE_FROM {
        let w = (area.width * 2 / 5).clamp(56, 80);
        let rest = area.width - w - 1;
        (
            Rect::new(area.x, area.y, rest, area.height),
            Rect::new(area.x + rest + 1, area.y, w, area.height),
            Rect::new(area.x + rest, area.y, 1, area.height),
        )
    } else {
        let h = (area.height * 9 / 20)
            .max(8)
            .min(area.height.saturating_sub(4));
        let rest = area.height.saturating_sub(h + 1);
        (
            Rect::new(area.x, area.y, area.width, rest),
            Rect::new(area.x, area.y + rest + 1, area.width, h),
            Rect::new(area.x, area.y + rest, area.width, 1),
        )
    }
}

/// The columns of a row at a width: key, value, updated, expires (0 when it is left out).
fn columns(model: &Model, room: usize) -> (usize, usize, usize, usize) {
    let longest = model
        .store
        .entries()
        .iter()
        .map(|entry| width(&entry.key))
        .max()
        .unwrap_or(0);
    let key = longest.clamp(3, (room / 3).max(3));
    // The times go when the value would get too narrow: expires first.
    let mut updated = UPDATED_W;
    let mut expires = EXPIRES_W;
    let value = |updated: usize, expires: usize| {
        let gaps = GAP * (1 + usize::from(updated > 0) + usize::from(expires > 0));
        room.saturating_sub(key + updated + expires + gaps)
    };
    if value(updated, expires) < 12 {
        expires = 0;
    }
    if value(updated, expires) < 12 {
        updated = 0;
    }
    (key, value(updated, expires), updated, expires)
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, area: Rect, line: Rect, model: &mut Model, theme: &Theme) {
    // The line between the scaffold and the panel.
    let rule = if line.width == 1 { "│" } else { "─" };
    let rows: Vec<Line> = (0..line.height)
        .map(|_| Line::styled(rule.repeat(line.width as usize), theme.border()))
        .collect();
    f.render_widget(Paragraph::new(rows), line);
    f.buffer_mut().set_style(area, theme.panel_style());
    if area.width < 12 || area.height < 3 {
        return;
    }
    model.frame.hit.push(area, Target::Store(StoreHit::Panel));
    let inner = Rect::new(area.x + 1, area.y, area.width - 2, area.height);
    if model.store.edit.is_some() {
        draw_edit(f, inner, model, theme);
    } else {
        draw_list(f, inner, model, theme);
    }
}

/// The header: the title, the count, Clear all.
fn draw_header(f: &mut Frame, at: Rect, model: &mut Model, theme: &Theme) {
    let count = model.store.len();
    let clear = button("Clear all")
        .variant(ButtonVariant::Ghost)
        .disabled(count == 0);
    let clear_w = clear.width().min(at.width);
    let title_w = at.width.saturating_sub(clear_w + 1) as usize;
    let mut spans = vec![Span::styled(
        truncate(TITLE, title_w),
        theme.text().add_modifier(Modifier::BOLD),
    )];
    if model.store.entries.is_some() {
        let rest = title_w.saturating_sub(width(TITLE) + 2);
        spans.push(Span::styled(
            format!("  {}", truncate(&key_count(count), rest)),
            theme.dim_text(),
        ));
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(at.x, at.y, title_w as u16, 1),
    );
    let clear_at = Rect::new(at.right().saturating_sub(clear_w), at.y, clear_w, 1);
    clear.draw(f, clear_at, theme);
    model
        .frame
        .hit
        .push(clear_at, Target::Store(StoreHit::Clear));
}

fn draw_list(f: &mut Frame, at: Rect, model: &mut Model, theme: &Theme) {
    draw_header(f, Rect::new(at.x, at.y, at.width, 1), model, theme);
    if model.store.entries.is_none() {
        return;
    }
    let body = Rect::new(at.x, at.y + 1, at.width, at.height - 1);
    if model.store.is_empty() {
        empty_state::draw(f, body, EMPTY, theme);
        return;
    }
    // Two columns: the cursor's mark, and a space.
    let room = at.width.saturating_sub(2) as usize;
    let (key_w, value_w, updated_w, expires_w) = columns(model, room);
    let cells = |key: &str, value: &str, updated: &str, expires: &str| {
        let mut cells = vec![(fit(key, key_w), 0), (fit(value, value_w), 1)];
        if updated_w > 0 {
            cells.push((fit(updated, updated_w), 2));
        }
        if expires_w > 0 {
            cells.push((fit(expires, expires_w), 3));
        }
        cells
    };
    let heading = cells("KEY", "VALUE", "UPDATED", "EXPIRES");
    let mut spans = vec![Span::raw("  ")];
    for (n, (text, _)) in heading.into_iter().enumerate() {
        if n > 0 {
            spans.push(Span::raw(" ".repeat(GAP)));
        }
        spans.push(Span::styled(text, theme.dim_text()));
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect::new(body.x, body.y, body.width, 1),
    );

    let rows = Rect::new(
        body.x,
        body.y + 1,
        body.width,
        body.height.saturating_sub(1),
    );
    let visible = rows.height as usize;
    let store = &mut model.store;
    let count = store.len();
    store.offset = store.offset.min(count.saturating_sub(visible.max(1)));
    if store.reveal {
        store.offset = nearest(store.offset, visible, store.cursor);
        store.reveal = false;
    }
    let now = store.now(model.ticks);
    let focus = model.focus == FOCUS;
    let store = &model.store;
    for (n, i) in (store.offset..count).take(visible).enumerate() {
        let entry = &store.entries()[i];
        let y = rows.y + n as u16;
        let row = Rect::new(rows.x, y, rows.width, 1);
        let value = short_value(&entry.value, VALUE_CHARS);
        let expires = expires_in(entry.expires, now);
        let expired = expires == "expired";
        let mut spans = vec![Span::styled(
            if focus && i == store.cursor {
                "▸ "
            } else {
                "  "
            },
            theme.focused_border(),
        )];
        for (n, (text, column)) in cells(
            &entry.key,
            &value,
            &updated_ago(entry.updated, now),
            &expires,
        )
        .into_iter()
        .enumerate()
        {
            if n > 0 {
                spans.push(Span::raw(" ".repeat(GAP)));
            }
            let style = match column {
                0 => theme.text(),
                1 => theme.muted_text(),
                3 if expired => theme.warn_text(),
                _ => theme.dim_text(),
            };
            spans.push(Span::styled(text, style));
        }
        let mut line = Line::from(spans);
        if i == store.cursor {
            line = line.patch_style(theme.selected_row());
        }
        f.render_widget(Paragraph::new(line), row);
        model.frame.hit.push(row, Target::Store(StoreHit::Row(i)));
    }
}

fn draw_edit(f: &mut Frame, at: Rect, model: &mut Model, theme: &Theme) {
    let focus = has_focus(model);
    let Some(edit) = model.store.edit.as_mut() else {
        return;
    };
    // The key, then Save and Cancel.
    let save = button("Save").hint("⌘S");
    let cancel = button("Cancel").variant(ButtonVariant::Ghost);
    let buttons_w = save.width() + 1 + cancel.width();
    let key_w = at.width.saturating_sub(buttons_w + 1);
    f.render_widget(
        Paragraph::new(Span::styled(
            truncate(&edit.key, key_w as usize),
            theme.text().add_modifier(Modifier::BOLD),
        )),
        Rect::new(at.x, at.y, key_w, 1),
    );
    let x = at.right().saturating_sub(buttons_w);
    let save_at = Rect::new(x, at.y, save.width().min(at.width), 1);
    let cancel_at = Rect::new(x + save.width() + 1, at.y, cancel.width(), 1).intersection(at);
    save.draw(f, save_at, theme);
    cancel.draw(f, cancel_at, theme);
    // The editor, and its status line under it.
    let box_at = Rect::new(at.x, at.y + 1, at.width, at.height.saturating_sub(2));
    edit.editor.focused = focus;
    edit.editor.draw(f, box_at, theme);
    let status_at = Rect::new(at.x, at.bottom() - 1, at.width, 1);
    let (text, style) = match (&edit.error, edit.saving) {
        (Some(error), _) => (error.as_str(), theme.err_text()),
        (None, true) => ("Saving…", theme.dim_text()),
        (None, false) if edit.editor.text() != edit.original => ("unsaved", theme.dim_text()),
        (None, false) => ("JSON", theme.dim_text()),
    };
    f.render_widget(
        Paragraph::new(Span::styled(truncate(text, at.width as usize), style)),
        status_at,
    );
    let hit = &mut model.frame.hit;
    hit.push(box_at, Target::Store(StoreHit::Editor));
    hit.push(save_at, Target::Store(StoreHit::Save));
    hit.push(cancel_at, Target::Store(StoreHit::Cancel));
}

// ------------------------------------------------------------------------------ input

/// A key while the panel has the focus; false when it is not the panel's, so the
/// window's table gets it (Tab, Ctrl+K, Esc on the list …).
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    if !has_focus(model) {
        return false;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if model.store.edit.is_some() {
        return edit_key(model, key, event);
    }
    let store = &mut model.store;
    let at = store.cursor;
    let last = store.len().saturating_sub(1);
    let to = match key.code {
        KeyCode::Down | KeyCode::Char('j') if !ctrl => (at + 1).min(last),
        KeyCode::Up | KeyCode::Char('k') if !ctrl => at.saturating_sub(1),
        KeyCode::Home | KeyCode::Char('g') if !ctrl => 0,
        KeyCode::End | KeyCode::Char('G') if !ctrl => last,
        KeyCode::PageDown => (at + 2 * HALF).min(last),
        KeyCode::PageUp => at.saturating_sub(2 * HALF),
        KeyCode::Char('d') if ctrl => (at + HALF).min(last),
        KeyCode::Char('u') if ctrl => at.saturating_sub(HALF),
        KeyCode::Enter => {
            edit_current(model);
            return true;
        }
        KeyCode::Char('d') | KeyCode::Delete if !ctrl => {
            delete_current(model);
            return true;
        }
        KeyCode::Char('C') if !ctrl => {
            clear_all(model);
            return true;
        }
        // Shift+C as a terminal with the kitty protocol may send it.
        KeyCode::Char('c') if key.modifiers == KeyModifiers::SHIFT => {
            clear_all(model);
            return true;
        }
        _ => return false,
    };
    store.move_to(to);
    store.reveal = true;
    model.dirty = true;
    true
}

fn edit_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && key.code == KeyCode::Char('s') {
        return save(model);
    }
    let Some(edit) = model.store.edit.as_mut() else {
        return false;
    };
    // Esc leaves the editor, unless its find box has the keys.
    if key.code == KeyCode::Esc && !edit.editor.find_open() {
        model.store.edit = None;
        model.dirty = true;
        return true;
    }
    edit.editor.focused = true;
    match edit.editor.handle(event) {
        Some(WidgetEvent::Changed) => {
            model.dirty = true;
            true
        }
        _ => {
            let wants = edit.editor.wants(key);
            model.dirty |= wants;
            wants
        }
    }
}

/// A click or the wheel on the panel; false when it is not on the panel.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) -> bool {
    if !shown(model) {
        return false;
    }
    let at = Position::new(mouse.column, mouse.row);
    let Some(Target::Store(hit)) = model.frame.hit.at(at) else {
        // A drag that left the editor still selects in it.
        if matches!(mouse.kind, MouseEventKind::Drag(MouseButton::Left)) && typing(model) {
            if let Some(edit) = model.store.edit.as_mut() {
                return edit.editor.handle(event).is_some();
            }
        }
        return false;
    };
    match mouse.kind {
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            let down = mouse.kind == MouseEventKind::ScrollDown;
            if let Some(edit) = model.store.edit.as_mut() {
                let _ = edit.editor.handle(event);
            } else {
                let store = &mut model.store;
                store.offset = if down {
                    (store.offset + 1).min(store.len().saturating_sub(1))
                } else {
                    store.offset.saturating_sub(1)
                };
            }
            model.dirty = true;
            return true;
        }
        MouseEventKind::Down(MouseButton::Left) => {}
        MouseEventKind::Drag(MouseButton::Left) if hit == StoreHit::Editor => {
            if let Some(edit) = model.store.edit.as_mut() {
                let _ = edit.editor.handle(event);
            }
            model.dirty = true;
            return true;
        }
        _ => return true,
    }
    model.focus = FOCUS;
    match hit {
        StoreHit::Panel => {}
        StoreHit::Row(i) => model.store.move_to(i),
        StoreHit::Clear => clear_all(model),
        StoreHit::Editor => {
            if let Some(edit) = model.store.edit.as_mut() {
                edit.editor.focused = true;
                let _ = edit.editor.handle(event);
            }
        }
        StoreHit::Save => {
            let _ = save(model);
        }
        StoreHit::Cancel => model.store.edit = None,
    }
    model.dirty = true;
    true
}

/// A bracketed paste into the editor.
pub fn paste(model: &mut Model, text: &str) -> bool {
    if !typing(model) {
        return false;
    }
    if let Some(edit) = model.store.edit.as_mut() {
        edit.editor.focused = true;
        let _ = edit.editor.handle(&Event::Paste(text.to_string()));
        model.dirty = true;
    }
    true
}

#[cfg(test)]
mod tests;
