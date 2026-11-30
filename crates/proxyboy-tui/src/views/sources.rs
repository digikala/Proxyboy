//! `Sources` of `crates/proxyboy-app/src/views/sources.rs` (Sources.tsx): the left
//! column. All flows, Trace, the pinned hosts (sorted by the chosen order, or arranged
//! by dragging), the apps on this machine, the devices and the hosts, each a scope of
//! the flow table; a menu on every host (pin, copy, skip, clear) and a field that
//! filters the hosts. The rows and what is folded are `model/sources.rs`.
//!
//! The app's rows are buttons, each its own Tab stop; here the list is one stop with a
//! cursor (↑ ↓ and `j k g G ^d ^u`, PageUp/PageDown, Home/End), Enter or Space presses
//! what the cursor is on, → and ← fold an app's or a device's hosts (← from a host goes
//! up to its app) and walk the Pinned caption's `all` and sort buttons, the menu key or
//! Shift+F10 opens the host's menu, Alt+↑ and Alt+↓ move a pinned host as a drag does.
//! The filter field is the next stop. Only the rows on screen are drawn.
//!
//! The mouse: a click opens a row (on a pinned host, the release does, so that a press
//! can become a drag to another place), a click on `▸`/`▾` folds, a right click opens
//! the host's menu, the wheel scrolls. As in the app, a click on a row does not take the
//! focus.

use crossterm::event::MouseEventKind;
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use proxyboy_logic::filters::Scope;
use proxyboy_logic::pins::move_pinned;

use super::context_menu;
use crate::actions;
use crate::model::frame::{MenuCommand, MenuEntry, MenuItem, MenuOwner, Target};
use crate::model::sources::{
    without_port, Item, Opens, Part, Press, RowItem, Rows, SectionItem, SourceHit, SourcesCommand,
    PINNED_SORT_LABELS,
};
use crate::model::ui::View;
use crate::model::{Focus, Model};
use crate::msg::HostRequest;
use crate::theme::Theme;
use crate::widgets::{truncate, width, WidgetEvent};

/// Rows the wheel moves.
const WHEEL_ROWS: isize = 3;

/// The label of the Pinned caption's sort button: the app's arrows icon has no glyph in
/// D7's set.
const SORT_LABEL: &str = "sort";

/// The scope of the Pinned caption's `all`.
fn every_pinned() -> Scope {
    Scope {
        client: None,
        host: None,
        pinned_only: true,
    }
}

/// React mounts the column with capture and the sources toggle; under 100 columns the
/// terminal hides it too. A remount starts afresh, and a menu of the column goes with
/// it.
pub fn sync_mounted(model: &mut Model, columns: u16) {
    let mounted =
        model.ui.view == View::Capture && super::frame::capture_layout(model, columns).sources;
    if model.sources.set_mounted(mounted) && !mounted {
        let owner = model.frame.menu.as_ref().map(|menu| menu.owner);
        if matches!(owner, Some(MenuOwner::SourcesHost | MenuOwner::SourcesSort)) {
            context_menu::close(model);
        }
    }
}

fn rows(model: &mut Model) -> Rows {
    model.sources.rows(&model.flows, &model.ui, &model.devices)
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let sidebar = Style::new().fg(theme.muted).bg(theme.sidebar);
    f.render_widget(Block::new().style(sidebar), area);
    // The list, then `border-t border-line p-2` and the filter field.
    let (list, foot) = if area.height >= 3 {
        let list = Rect::new(area.x, area.y, area.width, area.height - 2);
        (
            list,
            Some((area.y + area.height - 2, area.y + area.height - 1)),
        )
    } else {
        (area, None)
    };
    model.frame.hit.push(list, Target::Region(Focus::Sources));

    let rows = rows(model);
    let height = list.height as usize;
    let max = rows.items.len().saturating_sub(height);
    let state = &mut model.sources;
    state.height = height;
    state.offset = state.offset.min(max);
    let offset = state.offset;
    let has_focus = model.focus == Focus::Sources;
    let cursor = model.sources.cursor.clone();
    let mut drawn = Vec::new();
    let w = list.width as usize;
    for (position, (key, item)) in rows.items.iter().skip(offset).take(height).enumerate() {
        let y = list.y + position as u16;
        let row_area = Rect::new(list.x, y, list.width, 1);
        let at = position as u16;
        drawn.push(key.clone());
        let part = cursor
            .as_ref()
            .filter(|(k, _)| has_focus && k == key)
            .map(|(_, part)| *part);
        match item {
            Item::Row(row) => {
                let line = row_line(row, part.is_some(), w, theme);
                f.render_widget(Paragraph::new(line), row_area);
                model
                    .frame
                    .hit
                    .push(row_area, Target::Source(SourceHit::Row(at)));
                if row.expanded.is_some() && row.parent.is_none() {
                    model.frame.hit.push(
                        Rect::new(list.x + 1, y, 1.min(list.width.saturating_sub(1)), 1),
                        Target::Source(SourceHit::Toggle(at)),
                    );
                }
            }
            Item::Section(section) => {
                let (line, buttons) = section_line(section, part, w, theme);
                f.render_widget(Paragraph::new(line), row_area);
                model
                    .frame
                    .hit
                    .push(row_area, Target::Source(SourceHit::Row(at)));
                for (x, width, hit) in buttons {
                    model
                        .frame
                        .hit
                        .push(Rect::new(list.x + x, y, width, 1), Target::Source(hit));
                }
            }
            Item::NoHost(text) => {
                // `px-3.5 py-1 font-mono text-[11px] text-faint`
                let line = Line::styled(
                    format!("  {}", truncate(text, w.saturating_sub(3))),
                    theme.dim_text(),
                );
                f.render_widget(Paragraph::new(line), row_area);
            }
        }
    }
    model.sources.drawn = drawn;

    if let Some((line_y, field_y)) = foot {
        f.render_widget(
            Paragraph::new(Line::styled("─".repeat(w), theme.border())),
            Rect::new(area.x, line_y, area.width, 1),
        );
        let field_row = Rect::new(area.x, field_y, area.width, 1);
        let field_area = Rect::new(
            area.x + 1.min(area.width),
            field_y,
            area.width.saturating_sub(2),
            1,
        );
        let filter = &mut model.sources.filter;
        filter.focused = model.focus == Focus::SourcesFilter;
        filter.draw(f, field_area, theme);
        model
            .frame
            .hit
            .push(field_row, Target::Region(Focus::SourcesFilter));
    }
}

/// A row: the chevron in its left padding, the label (and quieter, the detail), the
/// count at the right. `bg-select font-semibold text-fg` while it is the scope shown.
fn row_line(row: &RowItem, cursor: bool, w: usize, theme: &Theme) -> Line<'static> {
    let mut base = if row.active {
        Style::new()
            .fg(theme.fg)
            .bg(theme.select)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(theme.muted)
    };
    if row.dragging {
        base = base.fg(theme.wire).add_modifier(Modifier::DIM);
    }
    let faint = base.fg(theme.faint).remove_modifier(Modifier::BOLD);
    let mut spans = Vec::new();
    let left = if row.parent.is_some() {
        spans.push(Span::styled("    ", base));
        4
    } else {
        let chevron = match &row.expanded {
            Some((true, _)) => "▾",
            Some((false, _)) => "▸",
            None => " ",
        };
        spans.push(Span::styled(" ", base));
        spans.push(Span::styled(chevron, faint));
        spans.push(Span::styled(" ", base));
        3
    };
    let count = row.count.map(|count| count.to_string()).unwrap_or_default();
    let count_w = width(&count);
    // A column between the label and the count, and one after the count.
    let room = w.saturating_sub(left + count_w + usize::from(count_w > 0) + 1);
    let label_style = if cursor {
        super::focused(base, theme)
    } else {
        base
    };
    let label = truncate(&row.label, room);
    let mut used = width(&label);
    spans.push(Span::styled(label, label_style));
    if let Some(detail) = &row.detail {
        if used < room {
            let detail = truncate(&format!(" · {detail}"), room - used);
            used += width(&detail);
            spans.push(Span::styled(detail, faint));
        }
    }
    let pad = w.saturating_sub(left + used + count_w + 1);
    spans.push(Span::styled(" ".repeat(pad), base));
    spans.push(Span::styled(count, faint));
    if w > left + used + count_w {
        spans.push(Span::styled(" ", base));
    }
    Line::from(spans)
}

/// A section's caption, folded with a `▸` after it; the Pinned caption carries `all`
/// and the sort button at the right. Answers the line and where its buttons are.
fn section_line(
    section: &SectionItem,
    cursor: Option<Part>,
    w: usize,
    theme: &Theme,
) -> (Line<'static>, Vec<(u16, u16, SourceHit)>) {
    let faint = theme.dim_text();
    let mut right: Vec<(String, Style, SourceHit)> = Vec::new();
    if let Some(actions) = section.pinned {
        let mut all = if actions.all_active {
            Style::new()
                .fg(theme.fg)
                .bg(theme.select)
                .add_modifier(Modifier::BOLD)
        } else {
            faint
        };
        if cursor == Some(Part::All) {
            all = super::focused(all, theme);
        }
        right.push(("all".into(), all, SourceHit::All));
        if actions.sort {
            let mut sort = faint;
            if cursor == Some(Part::Sort) {
                sort = super::focused(sort, theme);
            }
            right.push((SORT_LABEL.into(), sort, SourceHit::Sort));
        }
    }
    let right_w: usize = right.iter().map(|(t, _, _)| width(t) + 1).sum();
    let chevron = if section.open { "" } else { " ▸" };
    // `pl-[14px]` and `pr-[10px]`.
    let room = w.saturating_sub(2 + width(chevron) + right_w + 1);
    let mut title_style = faint;
    if cursor == Some(Part::Main) {
        title_style = super::focused(title_style, theme);
    }
    let title = truncate(&section.title.to_uppercase(), room);
    let used = 2 + width(&title) + width(chevron);
    let mut spans = vec![
        Span::raw("  "),
        Span::styled(title, title_style),
        Span::styled(chevron, faint),
    ];
    let mut x = w.saturating_sub(right_w + 1).max(used);
    spans.push(Span::raw(" ".repeat(x - used)));
    let mut buttons = Vec::new();
    for (text, style, hit) in right {
        let tw = width(&text);
        if x + 1 + tw > w {
            break;
        }
        spans.push(Span::raw(" "));
        buttons.push(((x + 1) as u16, tw as u16, hit));
        spans.push(Span::styled(text, style));
        x += 1 + tw;
    }
    (Line::from(spans), buttons)
}

// ----------------------------------------------------------------------------- input

/// The column's keys while the list or the filter has the focus. False for a key it
/// leaves to the window (Tab, Esc on an empty filter, the global keys).
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    match model.focus {
        Focus::Sources => list_key(model, key),
        Focus::SourcesFilter => filter_key(model, key, event),
        _ => false,
    }
}

/// Escape empties the field first; an empty field lets it through, and the window takes
/// the focus out of the field.
fn filter_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    match key.code {
        KeyCode::Esc => {
            if model.sources.query().is_empty() {
                return false;
            }
            model.sources.filter.set_text("");
            model.dirty = true;
            return true;
        }
        KeyCode::Tab | KeyCode::BackTab => return false,
        _ => {}
    }
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && actions::lookup(model, key).is_some()
    {
        return false;
    }
    let filter = &mut model.sources.filter;
    filter.focused = true;
    if filter.handle(event) == Some(WidgetEvent::Changed) {
        model.sources.offset = 0;
    }
    model.dirty = true;
    true
}

fn list_key(model: &mut Model, key: &KeyEvent) -> bool {
    let mods = key.modifiers;
    let plain = !mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    let alt = mods.contains(KeyModifiers::ALT);
    let shift = mods.contains(KeyModifiers::SHIFT);
    // Escape gives a drag up; the view stays.
    if key.code == KeyCode::Esc && model.sources.press.is_some() {
        model.sources.press = None;
        model.dirty = true;
        return true;
    }
    let rows = rows(model);
    let page = model.sources.height.max(1) as isize;
    match key.code {
        KeyCode::Up if alt => move_pinned_by_key(model, &rows, -1),
        KeyCode::Down if alt => move_pinned_by_key(model, &rows, 1),
        KeyCode::Down => step(model, &rows, 1),
        KeyCode::Up => step(model, &rows, -1),
        KeyCode::Char('j') if plain => step(model, &rows, 1),
        KeyCode::Char('k') if plain => step(model, &rows, -1),
        KeyCode::PageDown => step(model, &rows, page),
        KeyCode::PageUp => step(model, &rows, -page),
        KeyCode::Char('d') if ctrl => step(model, &rows, (page / 2).max(1)),
        KeyCode::Char('u') if ctrl => step(model, &rows, -(page / 2).max(1)),
        KeyCode::Home => step(model, &rows, isize::MIN),
        KeyCode::End => step(model, &rows, isize::MAX),
        KeyCode::Char('g') if plain && !shift => step(model, &rows, isize::MIN),
        // Shift+G arrives as `G`, or as `g` with Shift under the kitty protocol.
        KeyCode::Char('G') | KeyCode::Char('g') if plain => step(model, &rows, isize::MAX),
        KeyCode::Enter | KeyCode::Char(' ') if plain => {
            if let Some((index, part)) = current(model, &rows) {
                activate(model, &rows, index, part);
            }
        }
        KeyCode::Right if !ctrl && !alt => sideways(model, &rows, true),
        KeyCode::Left if !ctrl && !alt => sideways(model, &rows, false),
        KeyCode::Menu => menu_by_key(model, &rows),
        KeyCode::F(10) if shift => menu_by_key(model, &rows),
        _ => return false,
    }
    true
}

/// The cursor's item in `rows` and its button; the first row while it has none or its
/// item went.
fn current(model: &Model, rows: &Rows) -> Option<(usize, Part)> {
    match &model.sources.cursor {
        Some((key, part)) => rows.index_of(key).map(|index| (index, *part)),
        None => None,
    }
    .or_else(|| (!rows.items.is_empty()).then_some((0, Part::Main)))
}

fn set_cursor(model: &mut Model, rows: &Rows, index: usize, part: Part) {
    if let Some((key, _)) = rows.items.get(index) {
        model.sources.cursor = Some((key.clone(), part));
    }
    // Keep it in view.
    let state = &mut model.sources;
    let height = state.height.max(1);
    if index < state.offset {
        state.offset = index;
    } else if index >= state.offset + height {
        state.offset = index + 1 - height;
    }
    model.dirty = true;
}

/// The cursor `by` rows on among the rows that take it (a section's caption does).
fn step(model: &mut Model, rows: &Rows, by: isize) {
    let selectable: Vec<usize> = rows
        .items
        .iter()
        .enumerate()
        .filter(|(_, (_, item))| item.selectable())
        .map(|(index, _)| index)
        .collect();
    if selectable.is_empty() {
        return;
    }
    let at = model
        .sources
        .cursor
        .as_ref()
        .and_then(|(key, _)| rows.index_of(key))
        .and_then(|index| selectable.iter().position(|i| *i == index));
    let last = selectable.len() - 1;
    let next = match (at, by) {
        (_, isize::MIN) => 0,
        (_, isize::MAX) => last,
        (None, _) => 0,
        (Some(at), by) => at.saturating_add_signed(by).min(last),
    };
    set_cursor(model, rows, selectable[next], Part::Main);
}

/// → and ←: an app's or device's hosts shown or folded, a section opened or closed, a
/// host back up to its app, the Pinned caption's buttons walked.
fn sideways(model: &mut Model, rows: &Rows, right: bool) {
    let Some((index, part)) = current(model, rows) else {
        return;
    };
    let Some((key, item)) = rows.items.get(index) else {
        return;
    };
    match item {
        Item::Row(row) => {
            if let Some((open, fold)) = &row.expanded {
                if *open != right {
                    model.sources.toggle(fold);
                }
                set_cursor(model, rows, index, Part::Main);
            } else if let (Some(parent), false) = (&row.parent, right) {
                if let Some(up) = rows.index_of(parent) {
                    set_cursor(model, rows, up, Part::Main);
                }
            }
        }
        Item::Section(section) => {
            let parts: Vec<Part> = match section.pinned {
                Some(actions) if section.open => {
                    let mut parts = vec![Part::Main, Part::All];
                    if actions.sort {
                        parts.push(Part::Sort);
                    }
                    parts
                }
                _ => vec![Part::Main],
            };
            let at = parts.iter().position(|p| *p == part).unwrap_or(0);
            if right && !section.open {
                model.sources.toggle(section.key);
                set_cursor(model, rows, index, Part::Main);
            } else if right && at + 1 < parts.len() {
                set_cursor(model, rows, index, parts[at + 1]);
            } else if !right && at > 0 {
                set_cursor(model, rows, index, parts[at - 1]);
            } else if !right && section.open {
                model.sources.toggle(section.key);
                model.sources.cursor = Some((key.clone(), Part::Main));
                model.dirty = true;
            }
        }
        Item::NoHost(_) => {}
    }
}

/// Enter or Space on the cursor: what a click on that button does.
fn activate(model: &mut Model, rows: &Rows, index: usize, part: Part) {
    let Some((key, item)) = rows.items.get(index) else {
        return;
    };
    match (item, part) {
        (Item::Row(row), _) => open(model, &row.opens),
        (Item::Section(_), Part::All) => open(model, &Opens::Scope(every_pinned())),
        (Item::Section(_), Part::Sort) => open_sort_menu(model),
        (Item::Section(section), Part::Main) => {
            model.sources.toggle(section.key);
            model.sources.cursor = Some((key.clone(), Part::Main));
            model.dirty = true;
        }
        (Item::NoHost(_), _) => {}
    }
}

/// A row's scope shown in the flow table, or Trace opened.
fn open(model: &mut Model, opens: &Opens) {
    match opens {
        Opens::Scope(scope) => model.dirty |= model.ui.set_scope(scope.clone()),
        Opens::Trace => model.dirty |= model.ui.set_view(View::Trace),
    }
}

/// The menu of the host under the cursor, or the sort menu on the sort button, from the
/// keyboard, under the row.
fn menu_by_key(model: &mut Model, rows: &Rows) {
    let Some((index, part)) = current(model, rows) else {
        return;
    };
    if part == Part::Sort {
        open_sort_menu(model);
        return;
    }
    let Some((_, Item::Row(row))) = rows.items.get(index) else {
        return;
    };
    let Some(host) = row.menu_host.clone() else {
        return;
    };
    let at = index
        .checked_sub(model.sources.offset)
        .and_then(|position| {
            model
                .frame
                .hit
                .rect(Target::Source(SourceHit::Row(position as u16)))
        })
        .or_else(|| model.frame.hit.rect(Target::Region(Focus::Sources)))
        .map_or(Position::new(0, 0), |r| Position::new(r.x + 2, r.y + 1));
    host_menu(model, host, at);
}

/// Alt+↑ and Alt+↓ on a pinned host: one place up or down, as a drag would put it.
fn move_pinned_by_key(model: &mut Model, rows: &Rows, by: isize) {
    let Some((index, _)) = current(model, rows) else {
        return;
    };
    let Some((_, Item::Row(row))) = rows.items.get(index) else {
        return;
    };
    let Some(host) = &row.drag_host else {
        return;
    };
    let Some(from) = rows.shown_pinned.iter().position(|h| h == host) else {
        return;
    };
    let to = if by < 0 {
        match from.checked_sub(1) {
            Some(to) => to,
            None => return,
        }
    } else {
        from + 2
    };
    if to > rows.shown_pinned.len() {
        return;
    }
    if let Some(order) = move_pinned(&rows.all_pinned, &rows.shown_pinned, host, to) {
        model.dirty |= model.ui.arrange_pinned(order, &mut model.prefs);
        // The cursor stays with the host.
        let rows = self::rows(model);
        if let Some(at) = rows.index_of(&format!("pinned:{host}")) {
            set_cursor(model, &rows, at, Part::Main);
        }
    }
}

/// The item of a drawn row, by its place on screen.
fn drawn_item(model: &mut Model, at: u16) -> Option<(Rows, usize)> {
    let key = model.sources.drawn.get(at as usize)?.clone();
    let rows = rows(model);
    let index = rows.index_of(&key)?;
    Some((rows, index))
}

/// The mouse on the column. True when the event was the column's.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    let target = model.frame.hit.at(at);
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => match target {
            Some(Target::Source(SourceHit::Toggle(row))) => {
                let Some((rows, index)) = drawn_item(model, row) else {
                    return true;
                };
                if let Some((_, Item::Row(item))) = rows.items.get(index) {
                    if let Some((_, fold)) = &item.expanded {
                        model.sources.toggle(fold);
                    }
                }
                set_cursor(model, &rows, index, Part::Main);
                true
            }
            Some(Target::Source(SourceHit::Row(row))) => {
                let Some((rows, index)) = drawn_item(model, row) else {
                    return true;
                };
                set_cursor(model, &rows, index, Part::Main);
                match rows.items.get(index).map(|(_, item)| item) {
                    Some(Item::Section(section)) => model.sources.toggle(section.key),
                    Some(Item::Row(item)) => match &item.drag_host {
                        // The release opens it, unless the press became a drag.
                        Some(host) if rows.shown_pinned.len() >= 2 => {
                            model.sources.press = Some(Press {
                                host: host.clone(),
                                row: mouse.row,
                                index: None,
                                all: rows.all_pinned.clone(),
                                shown: rows.shown_pinned.clone(),
                            });
                        }
                        _ => open(model, &item.opens),
                    },
                    _ => {}
                }
                true
            }
            Some(Target::Source(SourceHit::All)) => {
                let rows = rows(model);
                if let Some(index) = rows.index_of("section:pinned") {
                    set_cursor(model, &rows, index, Part::All);
                }
                open(model, &Opens::Scope(every_pinned()));
                true
            }
            Some(Target::Source(SourceHit::Sort)) => {
                open_sort_menu(model);
                true
            }
            Some(Target::Region(Focus::SourcesFilter)) => {
                model.focus = Focus::SourcesFilter;
                let filter = &mut model.sources.filter;
                filter.focused = true;
                let _ = filter.handle(&Event::Mouse(*mouse));
                model.dirty = true;
                true
            }
            _ => false,
        },
        MouseEventKind::Drag(MouseButton::Left) if model.sources.press.is_some() => {
            drag_to(model, mouse.row);
            true
        }
        MouseEventKind::Up(MouseButton::Left) if model.sources.press.is_some() => {
            release(model, mouse.row, target);
            true
        }
        MouseEventKind::Down(MouseButton::Right) => match target {
            Some(Target::Source(SourceHit::Row(row))) => {
                if let Some((rows, index)) = drawn_item(model, row) {
                    if let Some((_, Item::Row(item))) = rows.items.get(index) {
                        if let Some(host) = item.menu_host.clone() {
                            host_menu(model, host, at);
                        }
                    }
                }
                true
            }
            Some(Target::Source(_)) => true,
            _ => false,
        },
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
            if matches!(
                target,
                Some(Target::Region(Focus::Sources) | Target::Source(_))
            ) =>
        {
            let by = if mouse.kind == MouseEventKind::ScrollDown {
                WHEEL_ROWS
            } else {
                -WHEEL_ROWS
            };
            let total = rows(model).items.len();
            let state = &mut model.sources;
            let max = total.saturating_sub(state.height);
            let next = state.offset.saturating_add_signed(by).min(max);
            if next != state.offset {
                state.offset = next;
                model.dirty = true;
            }
            true
        }
        _ => false,
    }
}

/// The pointer at terminal row `y` while a pinned host is pressed: once it is on
/// another row the press is a drag, and the host would land on the row it is over.
fn drag_to(model: &mut Model, y: u16) {
    let Some(list) = model.frame.hit.rect(Target::Region(Focus::Sources)) else {
        return;
    };
    let rows = rows(model);
    let Some(first) = rows.first_pinned else {
        return;
    };
    let Some(press) = model.sources.press.as_mut() else {
        return;
    };
    if press.index.is_none() && y == press.row {
        return;
    }
    let count = press.shown.len();
    let Some(from) = press.shown.iter().position(|h| *h == press.host) else {
        return;
    };
    let top = i64::from(list.y) + first as i64 - model.sources.offset as i64;
    let over = (i64::from(y) - top).clamp(0, count as i64 - 1) as usize;
    let index = if over < from { over } else { over + 1 };
    if press.index != Some(index) {
        press.index = Some(index);
        model.dirty = true;
    }
}

fn release(model: &mut Model, y: u16, target: Option<Target>) {
    let Some(press) = model.sources.press.take() else {
        return;
    };
    model.dirty = true;
    match press.index {
        Some(index) => {
            if let Some(order) = move_pinned(&press.all, &press.shown, &press.host, index) {
                model.dirty |= model.ui.arrange_pinned(order, &mut model.prefs);
            }
        }
        // Not a drag: released on its row, the press was a click.
        None if y == press.row && matches!(target, Some(Target::Source(SourceHit::Row(_)))) => {
            open(
                model,
                &Opens::Scope(Scope {
                    client: None,
                    host: Some(press.host),
                    pinned_only: false,
                }),
            );
        }
        None => {}
    }
}

// ---------------------------------------------------------------------------- menus

fn entry(label: &str, command: SourcesCommand) -> MenuEntry {
    MenuEntry::new(label, MenuCommand::Sources(command))
}

/// `host_menu`: Pin or Unpin, Copy host, Skip this host, Clear flows of this host.
fn host_menu(model: &mut Model, host: String, at: Position) {
    let pinned = model.ui.pinned_hosts.contains(&host);
    let items = vec![
        MenuItem::Item(entry(
            if pinned { "Unpin" } else { "Pin" },
            SourcesCommand::TogglePin(host.clone()),
        )),
        MenuItem::Item(entry("Copy host", SourcesCommand::CopyHost(host.clone()))),
        MenuItem::Separator,
        MenuItem::Item(entry("Skip this host", SourcesCommand::Skip(host.clone()))),
        MenuItem::Item(entry("Clear flows of this host", SourcesCommand::ClearHost(host)).danger()),
    ];
    context_menu::open(model, MenuOwner::SourcesHost, at, items);
}

/// `open_sort_menu`: the four orders, the one in effect ticked, under the button.
fn open_sort_menu(model: &mut Model) {
    let current = model.ui.pinned_sort;
    let items = PINNED_SORT_LABELS
        .iter()
        .map(|&(sort, label)| {
            MenuItem::Item(entry(label, SourcesCommand::Sort(sort)).checked(sort == current))
        })
        .collect();
    let at = model
        .frame
        .hit
        .rect(Target::Source(SourceHit::Sort))
        .map_or(Position::new(0, 1), |r| Position::new(r.x, r.y + 1));
    context_menu::open(model, MenuOwner::SourcesSort, at, items);
}

/// What an item of the column's menus does, once the menu has closed.
pub fn run_command(model: &mut Model, command: SourcesCommand) {
    match command {
        SourcesCommand::TogglePin(host) => {
            model.dirty |= model.ui.toggle_pinned(&host, &mut model.prefs);
        }
        // The app writes the clipboard and says nothing; only a failure is told here.
        SourcesCommand::CopyHost(host) => {
            let result = if cfg!(test) {
                Ok(())
            } else {
                crate::widgets::clipboard::copy(&host)
            };
            if let Err(error) = result {
                model.toast(error);
            }
        }
        SourcesCommand::Skip(host) => skip_host(model, &host),
        SourcesCommand::ClearHost(host) => {
            let ids: Vec<u64> = model
                .flows
                .by_id
                .values()
                .filter(|flow| flow.host == host)
                .map(|flow| flow.id)
                .collect();
            model.requests.push(HostRequest::ClearFlows(Some(ids)));
        }
        SourcesCommand::Sort(sort) => {
            model.dirty |= model.ui.set_pinned_sort(sort, &mut model.prefs);
        }
    }
}

/// Skip this host: left encrypted from now on, saved with the settings. The message
/// follows the save whatever it answered (`settings_saved`).
fn skip_host(model: &mut Model, host: &str) {
    let name = without_port(host).to_string();
    let Some(settings) = model.app.settings.clone() else {
        return;
    };
    if settings.ssl_exclude.contains(&name) {
        return;
    }
    let mut next = settings;
    next.ssl_exclude.push(name.clone());
    model.requests.push(HostRequest::SaveSettings(next));
    model.sources.skipping.push(name);
}

/// The host answered a save of the settings: a skip from the menu says so.
pub fn settings_saved(model: &mut Model) {
    if model.sources.skipping.is_empty() {
        return;
    }
    let name = model.sources.skipping.remove(0);
    model.toast(format!("{name} is skipped: left encrypted from now on"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use crate::model::ui::TOAST_TICKS;
    use crate::msg::{HostResult, Msg};
    use crate::views::test;
    use crate::widgets::test::{allowed, click_at, press, press_with, theme};
    use proxyboy_core::flow::FlowEvent;
    use proxyboy_logic::mock_traffic::{Mock, MockOptions};
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::Terminal;

    /// `--mock --seed 40 --quiet`: enough traffic for apps, a device and hosts; the
    /// device paired as Pixel 8.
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
        model.flows = Default::default();
        let _ = model.flows.apply(mock.events().try_recv().unwrap());
        model.devices.list = Some(proxyboy_core::DeviceList {
            token: String::new(),
            devices: vec![proxyboy_core::devices::Device {
                ip: "192.168.1.44".parse().unwrap(),
                name: "Pixel 8".into(),
                paired_at: 0,
            }],
        });
        model
    }

    /// The whole frame drawn at the model's size; the buffer, to crop.
    fn frame(model: &mut Model) -> Buffer {
        let (w, h) = model.size;
        let t = theme();
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| super::super::frame::draw(f, model, &t))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    /// The cells of `area` as lines of text, checked for D7.
    fn crop(buffer: &Buffer, area: Rect) -> String {
        let mut out = String::new();
        for y in area.top()..area.bottom() {
            let mut line = String::new();
            let mut skip = 0;
            for x in area.left()..area.right() {
                let symbol = buffer[(x, y)].symbol();
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                skip = width(symbol).saturating_sub(1);
                line.push_str(symbol);
            }
            for ch in line.chars() {
                assert!(allowed(ch), "glyph {ch:?} is outside D7");
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    /// The column as drawn in the frame: the snapshots leave out what other packages
    /// draw beside it.
    fn column(model: &mut Model) -> String {
        let buffer = frame(model);
        let list = model
            .frame
            .hit
            .rect(Target::Region(Focus::Sources))
            .expect("the column is drawn");
        let area = Rect::new(list.x, list.y, list.width, list.height + 2);
        crop(&buffer, area)
    }

    fn send(model: &mut Model, event: Event) {
        model.update(Msg::Term(event));
    }

    fn key(model: &mut Model, code: KeyCode) {
        send(model, press(code));
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn cursor(model: &Model) -> Option<&str> {
        model.sources.cursor.as_ref().map(|(k, _)| k.as_str())
    }

    /// The rect of the drawn row with `key`.
    fn row_rect(model: &Model, key: &str) -> Rect {
        let at = model
            .sources
            .drawn
            .iter()
            .position(|k| k == key)
            .unwrap_or_else(|| panic!("{key} is drawn"));
        model
            .frame
            .hit
            .rect(Target::Source(SourceHit::Row(at as u16)))
            .unwrap()
    }

    fn labels(model: &Model) -> Vec<String> {
        model
            .frame
            .menu
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|item| match item {
                MenuItem::Item(entry) => entry.label.clone(),
                MenuItem::Separator => "-".into(),
            })
            .collect()
    }

    fn choose(model: &mut Model, label: &str) {
        let menu = model.frame.menu.as_ref().unwrap();
        let index = menu
            .items
            .iter()
            .position(|item| matches!(item, MenuItem::Item(e) if e.label == label))
            .unwrap();
        while model.frame.menu.as_ref().unwrap().selected != Some(index) {
            key(model, KeyCode::Down);
        }
        key(model, KeyCode::Enter);
    }

    #[test]
    fn the_column_at_120x40() {
        let mut model = model(120, 40);
        insta::assert_snapshot!(column(&mut model));
    }

    #[test]
    fn the_column_at_200x60_with_a_pin_an_app_unfolded_and_a_scope() {
        let mut model = model(200, 60);
        let _ = model
            .ui
            .toggle_pinned("api.shop.example.com", &mut model.prefs);
        let _ = model
            .ui
            .toggle_pinned("static.shop.example.com", &mut model.prefs);
        model.sources.toggle("client:adb");
        let _ = model.ui.set_scope(Scope {
            client: None,
            host: Some("api.shop.example.com".into()),
            pinned_only: false,
        });
        model.focus = Focus::Sources;
        let _ = column(&mut model);
        key(&mut model, KeyCode::Char('j'));
        insta::assert_snapshot!(column(&mut model));
    }

    #[test]
    fn the_scope_shown_is_lit_and_the_cursor_is_underlined_in_wire() {
        let mut model = model(120, 40);
        let _ = model.ui.set_scope(Scope {
            client: Some("adb".into()),
            host: None,
            pinned_only: false,
        });
        model.focus = Focus::Sources;
        let _ = frame(&mut model);
        // The first ↓ puts the cursor on the first row, the next one on Trace.
        key(&mut model, KeyCode::Char('j'));
        key(&mut model, KeyCode::Char('j'));
        let buffer = frame(&mut model);
        let t = theme();
        let adb = row_rect(&model, "client:adb");
        let cell = &buffer[(adb.x + 3, adb.y)];
        assert_eq!(cell.symbol(), "a");
        assert_eq!(cell.bg, t.select);
        assert!(cell.modifier.contains(Modifier::BOLD));
        let all = row_rect(&model, "all");
        assert_ne!(buffer[(all.x + 3, all.y)].bg, t.select);
        let trace = row_rect(&model, "trace");
        let cell = &buffer[(trace.x + 3, trace.y)];
        assert_eq!(cell.fg, t.wire);
        assert!(cell.modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn under_100_columns_the_column_is_hidden() {
        let mut model = model(80, 24);
        let buffer = frame(&mut model);
        assert!(model
            .frame
            .hit
            .rect(Target::Region(Focus::Sources))
            .is_none());
        assert!(!crate::views::tab_order::stops(&model).contains(&Focus::Sources));
        // The flow table starts at the left edge.
        let table = model.frame.hit.rect(Target::Region(Focus::Flows)).unwrap();
        assert_eq!(table.x, 0);
        insta::assert_snapshot!(crop(&buffer, Rect::new(0, table.y, 40, 4)));
    }

    #[test]
    fn long_host_names_clip_with_an_ellipsis() {
        let mut model = model(120, 40);
        let long = "a-very-long-host-name-that-does-not-fit.staging.internal.example.com";
        let _ = model.flows.apply(vec![FlowEvent::Upsert {
            flows: vec![flow(9001, long, "https", Some(200))],
        }]);
        let out = column(&mut model);
        let line = out
            .lines()
            .find(|line| line.contains("a-very-long"))
            .expect("the host has a row");
        assert!(line.contains('…'), "{line}");
        assert!(line.trim_end().ends_with('1'), "the count stays: {line}");
        let w = model.frame.sources.size as usize;
        assert!(out.lines().all(|l| width(l) <= w));
    }

    #[test]
    fn the_cursor_walks_the_rows_and_enter_shows_the_scope() {
        let mut model = model(120, 40);
        let _ = column(&mut model);
        model.focus = Focus::Sources;
        let all = model.visible.ids().len();
        key(&mut model, KeyCode::Down);
        assert_eq!(cursor(&model), Some("all"));
        key(&mut model, KeyCode::Char('j'));
        assert_eq!(cursor(&model), Some("trace"));
        key(&mut model, KeyCode::Down);
        assert_eq!(cursor(&model), Some("section:apps"));
        // → shows an app's hosts; ← folds them; ← on a host goes up to its app.
        key(&mut model, KeyCode::Down);
        assert_eq!(cursor(&model), Some("client:adb"));
        key(&mut model, KeyCode::Right);
        assert!(model.sources.client_open("adb"));
        key(&mut model, KeyCode::Down);
        let host = cursor(&model).unwrap().to_string();
        assert!(host.starts_with("client:adb:"), "{host}");
        key(&mut model, KeyCode::Left);
        assert_eq!(cursor(&model), Some("client:adb"));
        key(&mut model, KeyCode::Left);
        assert!(!model.sources.client_open("adb"));
        // Enter on the app narrows the flow table to it.
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.ui.filter.scope.client.as_deref(), Some("adb"));
        let _ = column(&mut model);
        let shown = model.visible.ids().len();
        assert!(shown > 0 && shown < all, "{shown} of {all}");
        assert_eq!(model.focus, Focus::Sources);
        // G, then g; Enter on All flows shows everything again.
        key(&mut model, KeyCode::Char('G'));
        assert!(cursor(&model).unwrap().starts_with("host:"));
        key(&mut model, KeyCode::Char('g'));
        assert_eq!(cursor(&model), Some("all"));
        key(&mut model, KeyCode::Char(' '));
        assert_eq!(model.ui.filter.scope, proxyboy_logic::filters::EMPTY_SCOPE);
        // A section's caption folds on Enter.
        key(&mut model, KeyCode::Char('G'));
        while cursor(&model) != Some("section:hosts") {
            key(&mut model, KeyCode::Up);
        }
        key(&mut model, KeyCode::Enter);
        assert!(!model.sources.section_open("hosts"));
        // Trace opens its screen, and the focus goes with the column.
        key(&mut model, KeyCode::Char('g'));
        key(&mut model, KeyCode::Char('j'));
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.ui.view, View::Trace);
        assert_ne!(model.focus, Focus::Sources);
    }

    #[test]
    fn the_menu_key_pins_and_skips_and_clears_a_host() {
        let mut model = model(120, 40);
        model.app.settings = Some(proxyboy_core::Settings::default());
        let _ = column(&mut model);
        model.focus = Focus::Sources;
        key(&mut model, KeyCode::Char('G'));
        let host = cursor(&model)
            .unwrap()
            .trim_start_matches("host:")
            .to_string();
        key(&mut model, KeyCode::Menu);
        assert_eq!(model.focus, Focus::Popup);
        assert_eq!(
            labels(&model),
            [
                "Pin",
                "Copy host",
                "-",
                "Skip this host",
                "Clear flows of this host"
            ]
        );
        choose(&mut model, "Pin");
        assert_eq!(model.focus, Focus::Sources);
        assert_eq!(model.ui.pinned_hosts, std::slice::from_ref(&host));
        let _ = column(&mut model);
        assert!(model.sources.drawn.contains(&format!("pinned:{host}")));

        // Shift+F10 too; Unpin now.
        send(&mut model, press_with(KeyCode::F(10), KeyModifiers::SHIFT));
        assert_eq!(labels(&model)[0], "Unpin");
        key(&mut model, KeyCode::Esc);
        assert!(model.frame.menu.is_none());
        assert_eq!(model.focus, Focus::Sources);

        key(&mut model, KeyCode::Menu);
        choose(&mut model, "Skip this host");
        let asked = model.take_requests();
        let [HostRequest::SaveSettings(settings)] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        assert_eq!(settings.ssl_exclude, std::slice::from_ref(&host));
        assert!(model.ui.toast.is_none());
        model.update(Msg::Host(HostResult::SettingsSaved {
            settings: settings.clone(),
            result: Err("disk full".into()),
        }));
        // The message follows the save, whatever it answered.
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some(format!("{host} is skipped: left encrypted from now on").as_str())
        );
        for _ in 0..TOAST_TICKS {
            model.update(Msg::Tick);
        }

        key(&mut model, KeyCode::Menu);
        choose(&mut model, "Clear flows of this host");
        let ids: Vec<u64> = model
            .flows
            .by_id
            .values()
            .filter(|f| f.host == host)
            .map(|f| f.id)
            .collect();
        let asked = model.take_requests();
        let [HostRequest::ClearFlows(Some(cleared))] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        let mut cleared = cleared.clone();
        cleared.sort();
        let mut ids = ids;
        ids.sort();
        assert_eq!(cleared, ids);

        key(&mut model, KeyCode::Menu);
        choose(&mut model, "Copy host");
        assert!(model.ui.toast.is_none());
    }

    #[test]
    fn a_skip_names_the_host_once_and_without_its_port() {
        let mut model = model(120, 40);
        model.app.settings = Some(proxyboy_core::Settings {
            ssl_exclude: vec!["api.test".into()],
            ..Default::default()
        });
        run_command(&mut model, SourcesCommand::Skip("api.test:8443".into()));
        assert!(model.take_requests().is_empty());
        run_command(&mut model, SourcesCommand::Skip("cdn.test:443".into()));
        let asked = model.take_requests();
        let [HostRequest::SaveSettings(next)] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        assert_eq!(next.ssl_exclude, ["api.test", "cdn.test"]);
    }

    #[test]
    fn the_mouse_opens_folds_scrolls_and_right_click_opens_the_menu() {
        let mut model = model(120, 40);
        let _ = column(&mut model);
        let focus = model.focus;
        let adb = row_rect(&model, "client:adb");
        send(&mut model, click_at(adb.x + 6, adb.y));
        assert_eq!(model.ui.filter.scope.client.as_deref(), Some("adb"));
        // A click on a row does not take the focus.
        assert_eq!(model.focus, focus);
        let _ = column(&mut model);
        send(&mut model, click_at(adb.x + 1, adb.y));
        assert!(model.sources.client_open("adb"));
        let _ = column(&mut model);
        let apps = row_rect(&model, "section:apps");
        send(&mut model, click_at(apps.x + 3, apps.y));
        assert!(!model.sources.section_open("apps"));
        send(&mut model, click_at(apps.x + 3, apps.y));

        let _ = column(&mut model);
        let last = model
            .sources
            .drawn
            .iter()
            .rfind(|k| k.starts_with("host:"))
            .unwrap()
            .clone();
        let host = row_rect(&model, &last);
        send(
            &mut model,
            mouse(MouseEventKind::Down(MouseButton::Right), host.x + 4, host.y),
        );
        assert!(matches!(
            model.frame.menu.as_ref().map(|m| m.owner),
            Some(MenuOwner::SourcesHost)
        ));
        key(&mut model, KeyCode::Esc);

        // Shorter than its rows, the list scrolls with the wheel.
        model.size = (120, 14);
        let _ = column(&mut model);
        let list = model
            .frame
            .hit
            .rect(Target::Region(Focus::Sources))
            .unwrap();
        send(
            &mut model,
            mouse(MouseEventKind::ScrollDown, list.x + 2, list.y + 1),
        );
        assert_eq!(model.sources.offset, 3);
        send(
            &mut model,
            mouse(MouseEventKind::ScrollUp, list.x + 2, list.y + 1),
        );
        assert_eq!(model.sources.offset, 0);
    }

    #[test]
    fn a_pinned_host_drags_to_another_place_and_the_sort_menu_ticks_the_order() {
        let mut model = model(120, 40);
        for host in ["api.shop.example.com", "static.shop.example.com"] {
            let _ = model.ui.toggle_pinned(host, &mut model.prefs);
        }
        let _ = column(&mut model);
        assert_eq!(
            &model.sources.drawn[2..5],
            [
                "section:pinned",
                "pinned:api.shop.example.com",
                "pinned:static.shop.example.com"
            ]
        );
        let api = row_rect(&model, "pinned:api.shop.example.com");
        send(
            &mut model,
            mouse(MouseEventKind::Down(MouseButton::Left), api.x + 4, api.y),
        );
        send(
            &mut model,
            mouse(
                MouseEventKind::Drag(MouseButton::Left),
                api.x + 4,
                api.y + 1,
            ),
        );
        let _ = column(&mut model);
        assert_eq!(model.sources.drawn[3], "pinned:static.shop.example.com");
        send(
            &mut model,
            mouse(MouseEventKind::Up(MouseButton::Left), api.x + 4, api.y + 1),
        );
        assert_eq!(
            model.ui.pinned_sort,
            proxyboy_logic::pins::PinnedSort::Manual
        );
        assert_eq!(
            model.ui.pinned_order,
            ["static.shop.example.com", "api.shop.example.com"]
        );
        // The drag did not open the host.
        assert_eq!(model.ui.filter.scope, proxyboy_logic::filters::EMPTY_SCOPE);

        // A press and release on the same row is a click.
        let _ = column(&mut model);
        let cdn = row_rect(&model, "pinned:static.shop.example.com");
        send(
            &mut model,
            mouse(MouseEventKind::Down(MouseButton::Left), cdn.x + 4, cdn.y),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Up(MouseButton::Left), cdn.x + 4, cdn.y),
        );
        assert_eq!(
            model.ui.filter.scope.host.as_deref(),
            Some("static.shop.example.com")
        );

        // Alt+↓ moves the host under the cursor one place down.
        model.focus = Focus::Sources;
        let rows = rows(&mut model);
        let at = rows.index_of("pinned:static.shop.example.com").unwrap();
        set_cursor(&mut model, &rows, at, Part::Main);
        send(&mut model, press_with(KeyCode::Down, KeyModifiers::ALT));
        assert_eq!(
            model.ui.pinned_order,
            ["api.shop.example.com", "static.shop.example.com"]
        );
        assert_eq!(cursor(&model), Some("pinned:static.shop.example.com"));

        // The caption's buttons: → reaches `all`, then the sort button.
        let _ = column(&mut model);
        let at = rows.index_of("section:pinned").unwrap();
        set_cursor(&mut model, &rows, at, Part::Main);
        key(&mut model, KeyCode::Right);
        key(&mut model, KeyCode::Enter);
        assert!(model.ui.filter.scope.pinned_only);
        key(&mut model, KeyCode::Right);
        key(&mut model, KeyCode::Enter);
        assert_eq!(
            labels(&model),
            [
                "Sort by name",
                "Most flows first",
                "Recently pinned first",
                "Manual order"
            ]
        );
        let menu = model.frame.menu.as_ref().unwrap();
        assert!(matches!(&menu.items[3], MenuItem::Item(e) if e.checked == Some(true)));
        choose(&mut model, "Sort by name");
        assert_eq!(model.ui.pinned_sort, proxyboy_logic::pins::PinnedSort::Name);
    }

    #[test]
    fn the_filter_finds_hosts_and_esc_empties_it_then_leaves() {
        let mut model = model(120, 40);
        let _ = column(&mut model);
        key(&mut model, KeyCode::Tab);
        model.focus = Focus::Sources;
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.focus, Focus::SourcesFilter);
        for c in "static".chars() {
            key(&mut model, KeyCode::Char(c));
        }
        assert_eq!(model.sources.query(), "static");
        let out = column(&mut model);
        assert!(out.contains("static.shop.exam"));
        assert!(!out.contains("api.shop"));
        for c in "zzz".chars() {
            key(&mut model, KeyCode::Char(c));
        }
        let out = column(&mut model);
        assert!(out.contains("no host contains"), "{out}");
        let rows = rows(&mut model);
        assert_eq!(
            rows.items.last().map(|(_, item)| item),
            Some(&Item::NoHost("no host contains \"staticzzz\"".into()))
        );
        key(&mut model, KeyCode::Esc);
        assert!(model.sources.query().is_empty());
        assert_eq!(model.focus, Focus::SourcesFilter);
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.focus, Focus::Flows);
        // A click on the field gives it the focus.
        let _ = column(&mut model);
        let field = model
            .frame
            .hit
            .rect(Target::Region(Focus::SourcesFilter))
            .unwrap();
        send(&mut model, click_at(field.x + 3, field.y));
        assert_eq!(model.focus, Focus::SourcesFilter);
    }

    #[test]
    fn hiding_the_column_forgets_its_folds_and_filter() {
        let mut model = model(120, 40);
        model.sources.toggle("hosts");
        model.sources.filter.set_text("static");
        let _ = column(&mut model);
        let _ = model.ui.toggle_sources();
        let _ = frame(&mut model);
        assert!(model.sources.section_open("hosts"));
        assert!(model.sources.query().is_empty());
    }
}
