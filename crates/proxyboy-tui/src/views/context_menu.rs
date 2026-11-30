//! `ContextMenu` of `crates/proxyboy-app/src/views/context_menu.rs` (ContextMenu.tsx): a
//! menu at a cell, kept inside the frame, closed by a press outside it, Escape, the
//! terminal losing focus or being resized, or choosing an item (which closes it first,
//! then does what it says).
//!
//! Drawn last but the toast, with `Clear` and a `Block` (PLAN.md section 2). The app's
//! menu is for the pointer and has no arrow keys; a terminal needs them, so ↑ ↓ (and `k`
//! `j`, `g` `G`) move a highlight and Enter or Space chooses (decision 3). While it is
//! open it owns the keys (D5); Ctrl+Q still quits.
//!
//! The menu bar's items reach the terminal through these menus and the command bar
//! (CONVENTIONS.md, Keys and menus): `menu_entry` builds one from `proxyboy_logic::menu`
//! with its label, key and check mark.

use crossterm::event::{Event, KeyCode, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

use proxyboy_logic::command::LayoutChoice;
use proxyboy_logic::menu::{capturing_item, is_checked, menu_themes, MenuState, MENU_ITEMS};

use crate::actions::{self, Action};
use crate::model::frame::{Menu, MenuCommand, MenuEntry, MenuItem, MenuOwner, Target};
use crate::model::ui::DetailLayout;
use crate::model::{Focus, Model};
use crate::theme::Theme;
use crate::widgets::kbd::kbd;
use crate::widgets::{key, truncate, width};

/// `min-w-[190px]`, in columns.
const MIN_WIDTH: u16 = 24;
/// `snap_to_window_with_margin(4px)`.
const MARGIN: u16 = 1;

/// Opens a menu at `at`; the focus comes back to where it is now when it closes.
pub fn open(model: &mut Model, owner: MenuOwner, at: Position, items: Vec<MenuItem>) {
    let return_focus = match model.focus {
        Focus::Popup => model
            .frame
            .menu
            .as_ref()
            .map_or(Focus::default(), |menu| menu.return_focus),
        focus => focus,
    };
    model.frame.menu = Some(Menu {
        owner,
        at,
        items,
        selected: None,
        return_focus,
    });
    model.focus = Focus::Popup;
    model.dirty = true;
}

pub fn close(model: &mut Model) {
    if let Some(menu) = model.frame.menu.take() {
        if model.focus == Focus::Popup {
            model.focus = menu.return_focus;
        }
        model.dirty = true;
    }
}

/// Closes the menu, then does what the item says.
fn choose(model: &mut Model, index: usize) {
    let Some(menu) = &model.frame.menu else {
        return;
    };
    if !menu.enabled(index) {
        return;
    }
    let Some(MenuItem::Item(entry)) = menu.items.get(index).cloned() else {
        return;
    };
    close(model);
    match entry.command {
        MenuCommand::Copy(text) => copy(model, &text),
        MenuCommand::MenuBar(id) => super::frame::choose_menu_item(model, id),
        MenuCommand::Flow(command) => super::flow_table::run_command(model, command),
        MenuCommand::Sources(command) => super::sources::run_command(model, command),
        MenuCommand::Trace(command) => crate::screens::trace::run_command(model, command),
    }
}

/// Puts `text` on the clipboard and says so (`TopBar::copy`).
pub fn copy(model: &mut Model, text: &str) {
    // The tests do not touch the machine's clipboard.
    let result = if cfg!(test) {
        Ok(())
    } else {
        crate::widgets::clipboard::copy(text)
    };
    match result {
        Ok(()) => model.toast(format!("Copied {text}")),
        Err(error) => model.toast(error),
    }
}

/// Keys while the menu is open; every key is the menu's but Ctrl+Q.
pub fn handle_key(model: &mut Model, event: &Event) {
    let Some(key) = key(event) else {
        return;
    };
    if actions::is(Action::Quit, key) {
        model.quit = true;
        return;
    }
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let code = key.code;
    if code == KeyCode::Esc {
        close(model);
        return;
    }
    let Some(menu) = model.frame.menu.as_mut() else {
        return;
    };
    match code {
        KeyCode::Down | KeyCode::Char('j') if plain => menu.step(true),
        KeyCode::Up | KeyCode::Char('k') if plain => menu.step(false),
        KeyCode::Home | KeyCode::Char('g') if plain => menu.first(),
        KeyCode::End | KeyCode::Char('G') if plain => menu.last(),
        KeyCode::Enter | KeyCode::Char(' ') => {
            if let Some(index) = menu.selected {
                choose(model, index);
            }
        }
        _ => return,
    }
    model.dirty = true;
}

/// A press while the menu is open. True when the press was the menu's: on it, or on the
/// button that opened it (which would only open it again). A press anywhere else closes
/// it and goes on to what is under it, as `on_mouse_down_out` lets it.
pub fn handle_click(model: &mut Model, at: Position) -> bool {
    let Some(menu) = &model.frame.menu else {
        return false;
    };
    let owner = menu.owner;
    match model.frame.hit.at(at) {
        Some(Target::MenuItem(index)) => {
            choose(model, index);
            true
        }
        Some(Target::Menu) => true,
        target => {
            close(model);
            matches!(
                (owner, target),
                (
                    MenuOwner::Networks,
                    Some(Target::Top(crate::model::TopStop::Networks))
                )
            )
        }
    }
}

/// The menu's rectangle in `area`: as wide as its widest row, kept `MARGIN` inside.
pub fn rect(menu: &Menu, area: Rect) -> Rect {
    let has_choices = has_choices(menu);
    let widest = menu
        .items
        .iter()
        .map(|item| match item {
            MenuItem::Separator => 0,
            MenuItem::Item(entry) => row_width(entry, has_choices),
        })
        .max()
        .unwrap_or(0);
    let w = (widest + 2)
        .max(MIN_WIDTH)
        .min(area.width.saturating_sub(2 * MARGIN));
    let h = (menu.items.len() as u16 + 2).min(area.height.saturating_sub(2 * MARGIN));
    let max_x = area.right().saturating_sub(w + MARGIN);
    let max_y = area.bottom().saturating_sub(h + MARGIN);
    let x = menu.at.x.clamp(area.x + MARGIN, max_x.max(area.x));
    let y = menu.at.y.clamp(area.y + MARGIN, max_y.max(area.y));
    Rect::new(x, y, w, h)
}

/// A menu with choices keeps a column for the tick, so its labels line up.
fn has_choices(menu: &Menu) -> bool {
    menu.items
        .iter()
        .any(|item| matches!(item, MenuItem::Item(entry) if entry.checked.is_some()))
}

/// `px-2.5`, the tick's column, the label, `pl-4` and the key.
fn row_width(entry: &MenuEntry, has_choices: bool) -> u16 {
    let tick = if has_choices { 2 } else { 0 };
    let hint = entry.hint.as_deref().map_or(0, |h| 3 + width(&kbd(h)));
    (2 + tick + width(&entry.label) + hint) as u16
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    let Some(menu) = &model.frame.menu else {
        return;
    };
    let rect = rect(menu, area);
    if rect.width < 4 || rect.height < 3 {
        return;
    }
    let has_choices = has_choices(menu);
    f.render_widget(Clear, rect);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.strong_border().bg(theme.menu))
        .style(theme.menu_style());
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    model.frame.hit.push(rect, Target::Menu);

    let mut rows = Vec::new();
    for (index, item) in menu.items.iter().enumerate().take(inner.height as usize) {
        let row = Rect::new(inner.x, inner.y + index as u16, inner.width, 1);
        let room = inner.width as usize;
        let line = match item {
            // `mx-1.5 my-1 h-px bg-line`
            MenuItem::Separator => Line::styled("─".repeat(room), theme.border()),
            MenuItem::Item(entry) => {
                rows.push((row, index));
                entry_line(
                    entry,
                    has_choices,
                    menu.selected == Some(index),
                    room,
                    theme,
                )
            }
        };
        f.render_widget(Paragraph::new(line), row);
    }
    for (row, index) in rows {
        model.frame.hit.push(row, Target::MenuItem(index));
    }
}

fn entry_line(
    entry: &MenuEntry,
    has_choices: bool,
    selected: bool,
    room: usize,
    theme: &Theme,
) -> Line<'static> {
    let color = if entry.danger { theme.err } else { theme.fg };
    let mut base = Style::new().fg(color);
    if selected {
        base = base.bg(theme.select);
    }
    if entry.disabled {
        base = base.add_modifier(Modifier::DIM);
    }
    let tick = match (has_choices, entry.checked) {
        (false, _) => "",
        (true, Some(true)) => "✓ ",
        (true, _) => "  ",
    };
    let hint = entry.hint.as_deref().map(kbd);
    let hint_width = hint.as_deref().map_or(0, |h| 3 + width(h));
    let label_room = room.saturating_sub(2 + tick.len().min(2) + hint_width);
    let label = truncate(&entry.label, label_room);
    let used = 2 + if tick.is_empty() { 0 } else { 2 } + width(&label) + hint_width;
    let mut spans = vec![
        Span::styled(" ", base),
        Span::styled(tick.to_string(), base),
        Span::styled(label, base),
        Span::styled(" ".repeat(room.saturating_sub(used)), base),
    ];
    if let Some(hint) = hint {
        spans.push(Span::styled(format!("   {hint}"), base.fg(theme.faint)));
    }
    spans.push(Span::styled(" ", base));
    Line::from(spans)
}

/// What the menu bar shows of the window's state (`menu_state` of the app's `menu.rs`).
pub fn menu_state(model: &Model) -> MenuState {
    MenuState {
        capturing: model.app.status.as_ref().map(|s| s.engine.capturing),
        theme: model.theme,
        themes: menu_themes(),
        layout: match model.ui.detail_layout {
            DetailLayout::Right => LayoutChoice::Right,
            DetailLayout::Bottom => LayoutChoice::Bottom,
            DetailLayout::Hidden => LayoutChoice::Hidden,
        },
        sources: model.ui.sources_visible,
        follow: model.ui.follow,
        agents: model.app.mcp.as_ref().is_some_and(|mcp| mcp.enabled),
    }
}

/// An item of the menu bar as a context menu entry: its label (the capture item's flips
/// with the state, and is disabled until the state is known), its accelerator and its
/// check mark. The flow table's and the sources' menus (WP6, WP7) are built with it.
#[allow(dead_code)]
pub fn menu_entry(id: &'static str, state: &MenuState) -> Option<MenuEntry> {
    let spec = MENU_ITEMS.iter().find(|item| item.id == id)?;
    let (label, enabled) = if id == "capturing" {
        capturing_item(state.capturing)
    } else {
        (spec.label, true)
    };
    let mut entry = MenuEntry::new(label, MenuCommand::MenuBar(id)).disabled(!enabled);
    if let Some(accelerator) = spec.accelerator {
        entry = entry.hint(accelerator_hint(accelerator));
    }
    if let Some(checked) = is_checked(id, state) {
        entry = entry.checked(checked);
    }
    Some(entry)
}

/// `CmdOrCtrl+K` as the hints write it, the Mac way (`⌘K`); `kbd` spells it out.
#[allow(dead_code)]
fn accelerator_hint(accelerator: &str) -> String {
    let mut out = String::new();
    let mut shift = false;
    for part in accelerator.split('+') {
        match part {
            "CmdOrCtrl" => out.push('⌘'),
            "Alt" => out.insert(0, '⌥'),
            "Shift" => shift = true,
            key => out.push_str(key),
        }
    }
    let out = kbd(&out);
    if shift {
        out.replacen("Ctrl+", "Ctrl+Shift+", 1)
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::test;
    use crate::widgets::test::{click_at, press, render, theme};

    fn networks(model: &mut Model) {
        let items = crate::views::top_bar::network_items(model).unwrap();
        open(model, MenuOwner::Networks, Position::new(50, 1), items);
    }

    #[test]
    fn the_networks_menu_lists_every_address_with_its_network() {
        let mut model = test::model(80, 24);
        networks(&mut model);
        let t = theme();
        let out = render(80, 10, |f| draw(f, f.area(), &mut model, &t));
        insta::assert_snapshot!(out);
    }

    #[test]
    fn the_arrows_choose_and_the_focus_comes_back() {
        let mut model = test::model(80, 24);
        model.focus = Focus::Sources;
        networks(&mut model);
        assert_eq!(model.focus, Focus::Popup);
        handle_key(&mut model, &press(KeyCode::Char('j')));
        handle_key(&mut model, &press(KeyCode::Down));
        handle_key(&mut model, &press(KeyCode::Down));
        // Past the separator to this Mac.
        assert_eq!(model.frame.menu.as_ref().unwrap().selected, Some(3));
        handle_key(&mut model, &press(KeyCode::Enter));
        assert!(model.frame.menu.is_none());
        assert_eq!(model.focus, Focus::Sources);
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Copied 127.0.0.1:9090")
        );
    }

    #[test]
    fn escape_and_a_press_outside_close_it() {
        let mut model = test::model(80, 24);
        networks(&mut model);
        handle_key(&mut model, &press(KeyCode::Esc));
        assert!(model.frame.menu.is_none());
        assert_eq!(model.focus, Focus::Flows);

        networks(&mut model);
        let t = theme();
        let _ = render(80, 10, |f| draw(f, f.area(), &mut model, &t));
        let Event::Mouse(m) = click_at(2, 8) else {
            unreachable!()
        };
        assert!(!handle_click(&mut model, Position::new(m.column, m.row)));
        assert!(model.frame.menu.is_none());
    }

    #[test]
    fn menu_bar_items_carry_their_label_key_and_check_mark() {
        let mut model = test::model(80, 24);
        let state = menu_state(&model);
        let sources = menu_entry("sources", &state).unwrap();
        assert_eq!(sources.label, "Sources Column");
        assert_eq!(kbd(sources.hint.as_deref().unwrap()), "Ctrl+Alt+S");
        assert_eq!(sources.checked, Some(true));
        let capturing = menu_entry("capturing", &state).unwrap();
        assert_eq!(capturing.label, "Pause Capture");
        assert_eq!(capturing.hint.as_deref(), Some("Ctrl+Shift+R"));
        assert!(!capturing.disabled);
        model.app.status = None;
        let capturing = menu_entry("capturing", &menu_state(&model)).unwrap();
        assert!(capturing.disabled);
        let right = menu_entry("layout-right", &state).unwrap();
        assert_eq!(right.checked, Some(true));
        assert_eq!(right.label, "Inspector on the Right");
        assert!(menu_entry("nothing", &state).is_none());
    }
}
