//! The window frame of `crates/reroute-app/src/views/frame.rs` (App.tsx): the top bar,
//! the view, the status bar, the dialog, the menu and the toast, and the window's keys
//! (`useGlobalShortcuts`) with the Esc chain.
//!
//! Capture is laid out at three breakpoints by columns (ARCHITECTURE.md D6): under 100
//! the sources column hides and an inspector on the right goes below the flows; under
//! 140 the flow table hides its optional columns (`views/flow_table.rs` reads
//! `breakpoint`); from 140 on everything shows. `layout right|bottom|hidden` and the
//! sources toggle still decide above 100 columns. Capture is the live rules, the find
//! row, the sources and the flow table with the inspector beside or below it, each
//! from its own module under `views/`; every other view is its screen under
//! `screens/`. The dialog, the file picker, an open list, the menu and the toast are
//! drawn last, over everything.
//!
//! Events go, in order, to the dialog, the menu or the command bar when one is open (each
//! owns the keys), then to the control that has the focus, then to the action table
//! (`actions::lookup`).

use crossterm::event::{Event, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::widgets::Block;
use ratatui::Frame;

use reroute_logic::command::Command;
use reroute_logic::menu::{menu_action, MenuAction, MenuContext};

use super::{context_menu, find_row, flow_table, live_rules, status_bar, tab_order, top_bar};
use crate::actions::{self, Action};
use crate::commands::{self, FlowVerb};
use crate::model::frame::{MenuOwner, Target};
use crate::model::ui::{
    ConnectPart, DetailLayout, Dialog, PairRequest, RuleToolView, ToolTarget, View,
};
use crate::model::{Focus, Model, ScreenPart, Split, StatusStop, TopStop};
use crate::msg::HostRequest;
use crate::theme::Theme;
use crate::widgets::splitter::Splitter;
use crate::widgets::toast::toast;
use crate::widgets::{is_activate, key, WidgetEvent};

/// Under this many columns the sources column hides and the inspector goes below the
/// flows; under `FULL_TABLE` the optional flow columns hide.
pub const NARROW: u16 = 100;
pub const FULL_TABLE: u16 = 140;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breakpoint {
    /// Under 100 columns.
    Narrow,
    /// 100 to 139: the flow table without its optional columns.
    Medium,
    /// 140 and up.
    Wide,
}

pub fn breakpoint(columns: u16) -> Breakpoint {
    if columns < NARROW {
        Breakpoint::Narrow
    } else if columns < FULL_TABLE {
        Breakpoint::Medium
    } else {
        Breakpoint::Wide
    }
}

/// What capture shows at a width: the sources column, and the inspector and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureLayout {
    pub sources: bool,
    /// None while hidden (`layout hidden`) or closed with its button.
    pub inspector: Option<DetailLayout>,
}

pub fn capture_layout(model: &Model, columns: u16) -> CaptureLayout {
    let narrow = breakpoint(columns) == Breakpoint::Narrow;
    let layout = match model.ui.detail_layout {
        DetailLayout::Right if narrow => DetailLayout::Bottom,
        layout => layout,
    };
    CaptureLayout {
        sources: model.ui.sources_visible && !narrow,
        inspector: (layout != DetailLayout::Hidden && !model.ui.detail_closed).then_some(layout),
    }
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, model: &mut Model, theme: &Theme) {
    let area = f.area();
    model.size = (area.width, area.height);
    model.frame.hit.clear();
    super::sources::sync_mounted(model, area.width);
    let _ = model.visible.refresh(&model.flows, &model.ui);
    f.render_widget(Block::new().style(theme.page()), area);

    let [top, body, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    top_bar::draw(f, top, model, theme);
    match model.ui.view {
        View::Capture => capture(f, body, model, theme),
        View::Diff => crate::screens::diff::draw(f, body, model, theme),
        View::Trace => crate::screens::trace::draw(f, body, model, theme),
        View::Connect => crate::screens::connect::draw(f, body, model, theme),
        View::Rule(_) => crate::screens::rules::draw(f, body, model, theme),
    }
    status_bar::draw(f, status, model, theme);
    find_row::draw_popups(f, area, model, theme);
    crate::screens::rules::draw_popups(f, area, model, theme);

    if model.ui.command_open {
        super::command_bar::draw(f, area, model, theme);
    }
    // The file and folder picker, over the screen and the command bar (WP12).
    crate::screens::mock::pick::draw(f, area, model, theme);
    if let Some(dialog) = model.ui.dialog {
        crate::screens::update_dialog::draw(f, area, dialog, model, theme);
    } else {
        crate::screens::update_dialog::closed(model);
    }
    if model.frame.menu.is_some() {
        refresh_menu(model);
        context_menu::draw(f, area, model, theme);
    }
    if let Some(message) = &model.ui.toast {
        toast(message.text.clone()).draw(f, area, theme);
    }
}

/// The `+1` list follows the status while it is open (TopBar.tsx builds it on every
/// render).
fn refresh_menu(model: &mut Model) {
    let owner = model.frame.menu.as_ref().map(|menu| menu.owner);
    if owner == Some(MenuOwner::Networks) {
        if let Some(items) = top_bar::network_items(model) {
            if let Some(menu) = model.frame.menu.as_mut() {
                if menu.items != items {
                    menu.items = items;
                    menu.selected = None;
                }
            }
        }
    }
}

/// `Capture` of App.tsx: the live rules, the find row, the sources, the flows and the
/// inspector.
fn capture(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    let find = find_row::height(model, area.width);
    let [live, find_area, work] = Layout::vertical([
        Constraint::Length(live_rules::height(model, area.width)),
        Constraint::Length(find),
        Constraint::Fill(1),
    ])
    .areas(area);
    live_rules::draw(f, live, model, theme);
    if find > 0 {
        find_row::draw(f, find_area, model, theme);
    }

    let layout = capture_layout(model, area.width);
    let focus = model.focus;
    let rest = if layout.sources {
        let splitter = &mut model.frame.sources;
        splitter.focused = focus == Focus::Splitter(Split::Sources);
        let (sources, rest) = splitter.draw(f, work, theme);
        let (_, line, _) = splitter.split(work);
        model
            .frame
            .hit
            .push(line, Target::Region(Focus::Splitter(Split::Sources)));
        super::sources::draw(f, sources, model, theme);
        rest
    } else {
        work
    };
    match layout.inspector {
        None => flow_table::draw(f, rest, model, theme),
        Some(where_) => {
            let bottom = where_ == DetailLayout::Bottom;
            let splitter: &mut Splitter = model.frame.splitter_mut(Split::Inspector, bottom);
            splitter.focused = focus == Focus::Splitter(Split::Inspector);
            let (flows, inspector) = splitter.draw(f, rest, theme);
            let (_, line, _) = splitter.split(rest);
            model
                .frame
                .hit
                .push(line, Target::Region(Focus::Splitter(Split::Inspector)));
            flow_table::draw(f, flows, model, theme);
            super::inspector::draw::draw(f, inspector, model, theme);
        }
    }
}

// ----------------------------------------------------------------------------- events

/// What the terminal sent, through the frame to whatever has it.
pub fn handle(model: &mut Model, event: &Event) {
    let _ = model.visible.refresh(&model.flows, &model.ui);
    match event {
        Event::Key(_) => {
            if let Some(key) = key(event) {
                handle_key(model, key, event);
            }
        }
        Event::Mouse(mouse) => handle_mouse(model, mouse, event),
        // This Mac's networks change while the app runs (Wi-Fi, a VPN): look again when
        // the terminal comes back (`observe_window_activation`).
        Event::FocusGained => {
            if model.app.status.is_some() {
                model.requests.push(HostRequest::GetStatus);
            }
        }
        // A menu closes when the window loses the focus.
        Event::FocusLost => {
            if model.frame.menu.is_some() {
                context_menu::close(model);
            }
            // The redirect's host field lets go as the terminal does (WP13).
            crate::screens::redirect::focus_lost(model);
        }
        // Nothing below the picker takes a paste while it is open (WP12).
        Event::Paste(_) if model.frame.picker.is_some() => {}
        // Diff takes a paste into a side or its path field (WP16).
        Event::Paste(text)
            if model.ui.view == View::Diff
                && model.ui.dialog.is_none()
                && model.frame.menu.is_none()
                && !model.ui.command_open =>
        {
            crate::screens::diff::handle_paste(model, text)
        }
        // Trace's text filter takes one (WP17).
        Event::Paste(text)
            if model.ui.view == View::Trace
                && model.ui.dialog.is_none()
                && model.frame.menu.is_none()
                && !model.ui.command_open =>
        {
            crate::screens::trace::handle_paste(model, text)
        }
        // Connect's fields take one (WP18).
        Event::Paste(text)
            if model.ui.view == View::Connect
                && model.ui.dialog.is_none()
                && model.frame.menu.is_none()
                && !model.ui.command_open =>
        {
            crate::screens::connect::handle_paste(model, text)
        }
        // A rule screen's fields take one (WP11).
        Event::Paste(text)
            if matches!(model.ui.view, View::Rule(_))
                && model.ui.dialog.is_none()
                && model.frame.menu.is_none()
                && !model.ui.command_open =>
        {
            crate::screens::rules::handle_paste(model, text)
        }
        // The command bar takes a paste into its field (WP10).
        Event::Paste(text) if model.ui.command_open && model.ui.dialog.is_none() => {
            super::command_bar::paste(model, text)
        }
        // Pastes are the command bar's and the fields' (WP10 on); resizes the model's.
        // The find row's text field takes one (WP9).
        Event::Paste(text) if model.focus == Focus::Find && model.ui.view == View::Capture => {
            find_row::handle_paste(model, text)
        }
        Event::Paste(_) | Event::Resize(..) => {}
    }
    tab_order::settle(model);
}

fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) {
    // The dialog is modal and handles its own Escape; the window's keys wait for it.
    if model.ui.dialog.is_some() {
        if actions::is(Action::Quit, key) {
            model.quit = true;
        } else {
            crate::screens::update_dialog::handle(model, event);
        }
        return;
    }
    if crate::screens::mock::pick::is_open(model) {
        crate::screens::mock::pick::handle(model, event);
        return;
    }
    if model.frame.menu.is_some() {
        context_menu::handle_key(model, event);
        return;
    }
    // The command bar has the keyboard and steps back itself (WP10).
    if model.ui.command_open {
        if actions::is(Action::Quit, key) {
            model.quit = true;
        } else {
            super::command_bar::handle_key(model, key, event);
        }
        return;
    }
    if focused_control(model, key, event) {
        return;
    }
    if let Some(action) = actions::lookup(model, key) {
        run(model, action);
    }
}

/// The control that has the focus takes its keys first: Enter and Space press a bar's
/// button, the arrows move a splitter's line.
fn focused_control(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    match model.focus {
        Focus::Screen(ScreenPart::Diff | ScreenPart::DiffStop(_))
            if model.ui.view == View::Diff =>
        {
            crate::screens::diff::handle_key(model, key, event)
        }
        Focus::Screen(
            ScreenPart::Rule(_)
            | ScreenPart::RuleList
            | ScreenPart::RuleEditor
            | ScreenPart::RuleRail
            | ScreenPart::Store,
        ) if matches!(model.ui.view, View::Rule(_)) => {
            crate::screens::rules::handle_key(model, key, event)
        }
        Focus::Screen(
            ScreenPart::TraceFilters | ScreenPart::TraceList | ScreenPart::TraceDetail,
        ) if model.ui.view == View::Trace => crate::screens::trace::handle_key(model, key, event),
        Focus::Screen(ScreenPart::Connect(_) | ScreenPart::ConnectStop(_))
            if model.ui.view == View::Connect =>
        {
            crate::screens::connect::handle_key(model, key, event)
        }
        Focus::TopBar(stop) if is_activate(key) => {
            press_top(model, stop);
            true
        }
        Focus::StatusBar(stop) if is_activate(key) => {
            press_status(model, stop);
            true
        }
        Focus::Flows if model.ui.view == View::Capture => flow_table::handle_key(model, key),
        Focus::FlowHeader(_) | Focus::FlowEdge(_) if model.ui.view == View::Capture => {
            flow_table::handle_header_key(model, key)
        }
        Focus::Inspector(_) if model.ui.view == View::Capture => {
            super::inspector::handle_key(model, key, event)
        }
        Focus::Sources | Focus::SourcesFilter if model.ui.view == View::Capture => {
            super::sources::handle_key(model, key, event)
        }
        Focus::Find if model.ui.view == View::Capture => find_row::handle_key(model, key, event),
        Focus::LiveRules if model.ui.view == View::Capture => {
            live_rules::handle_key(model, key, event)
        }
        Focus::Splitter(split) => {
            let bottom =
                capture_layout(model, model.size.0).inspector == Some(DetailLayout::Bottom);
            let splitter = model.frame.splitter_mut(split, bottom);
            splitter.focused = true;
            match splitter.handle(event) {
                Some(WidgetEvent::Changed) => {
                    save_splitter(model, split, bottom);
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn save_splitter(model: &mut Model, split: Split, bottom: bool) {
    let splitter = model.frame.splitter_mut(split, bottom);
    let (key, size) = (splitter.storage_key.clone(), splitter.size);
    model.prefs.set_splitter(&key, size);
    model.dirty = true;
}

fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) {
    // The dialog is modal: its buttons, the wheel over its change log, the scrim (WP19).
    // Below here no dialog is open.
    if model.ui.dialog.is_some() {
        crate::screens::update_dialog::handle(model, event);
        return;
    }
    // The picker owns the mouse while it is open (WP12).
    if crate::screens::mock::pick::is_open(model) {
        crate::screens::mock::pick::handle(model, event);
        return;
    }
    // The find row's open list and controls, the live rules' chips (WP9).
    if model.frame.menu.is_none()
        && !model.ui.command_open
        && (find_row::handle_mouse(model, mouse, event)
            || live_rules::handle_mouse(model, mouse, event))
    {
        return;
    }
    // A splitter's drag, from the press on its line to the release.
    if model.ui.view == View::Capture && !model.ui.command_open {
        let bottom = capture_layout(model, model.size.0).inspector == Some(DetailLayout::Bottom);
        for split in [Split::Sources, Split::Inspector] {
            let drawn = model
                .frame
                .hit
                .rect(Target::Region(Focus::Splitter(split)))
                .is_some();
            let splitter = model.frame.splitter_mut(split, bottom);
            if !drawn && !splitter.dragging {
                continue;
            }
            match splitter.handle(event) {
                Some(WidgetEvent::Pressed) => {
                    if model.frame.menu.is_some() {
                        context_menu::close(model);
                    }
                    model.focus = Focus::Splitter(split);
                    model.dirty = true;
                    return;
                }
                Some(WidgetEvent::Changed) => {
                    model.dirty = true;
                    return;
                }
                Some(WidgetEvent::Submitted) => {
                    save_splitter(model, split, bottom);
                    return;
                }
                _ => {}
            }
        }
    }
    let at = Position::new(mouse.column, mouse.row);
    // A rule screen: its list, controls and rail, the wheel (WP11).
    if matches!(model.ui.view, View::Rule(_))
        && model.frame.menu.is_none()
        && !model.ui.command_open
        && crate::screens::rules::handle_mouse(model, mouse, event)
    {
        return;
    }
    // Diff: its controls, rows and pickers, the wheel over its list (WP16).
    if model.ui.view == View::Diff
        && model.frame.menu.is_none()
        && !model.ui.command_open
        && crate::screens::diff::handle_mouse(model, mouse, event)
    {
        return;
    }
    // Trace: its chips, field, rows and buttons, the wheel over its list (WP17).
    if model.ui.view == View::Trace
        && model.frame.menu.is_none()
        && !model.ui.command_open
        && crate::screens::trace::handle_mouse(model, mouse, event)
    {
        return;
    }
    // Connect: its controls and fields, the wheel over the page (WP18).
    if model.ui.view == View::Connect
        && model.frame.menu.is_none()
        && !model.ui.command_open
        && crate::screens::connect::handle_mouse(model, mouse, event)
    {
        return;
    }
    // The flow table: its rows, headers and edges, the wheel over it, a column's drag.
    if model.ui.view == View::Capture && !model.ui.command_open {
        if mouse.kind == MouseEventKind::Down(MouseButton::Right) && model.frame.menu.is_some() {
            // A right press on the menu is nothing; anywhere else it closes the menu
            // and goes on to what is under it.
            if matches!(
                model.frame.hit.at(at),
                Some(Target::Menu | Target::MenuItem(_))
            ) {
                return;
            }
            context_menu::close(model);
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && model.frame.menu.is_some()
            && context_menu::handle_click(model, at)
        {
            return;
        }
        if flow_table::handle_mouse(model, mouse) {
            return;
        }
        if super::inspector::handle_mouse(model, mouse) {
            return;
        }
        if super::sources::handle_mouse(model, mouse) {
            return;
        }
    }
    if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
        return;
    }
    if model.frame.menu.is_some() && context_menu::handle_click(model, at) {
        return;
    }
    if model.ui.command_open {
        match model.frame.hit.at(at) {
            Some(Target::CommandRow(index)) => super::command_bar::click_row(model, index),
            Some(Target::CommandBar) => {}
            _ => set_command_open(model, false),
        }
        return;
    }
    match model.frame.hit.at(at) {
        // The bars' controls do not take the focus on a press (`prevent_default`).
        Some(Target::Top(stop)) => press_top(model, stop),
        Some(Target::Status(stop)) => press_status(model, stop),
        Some(Target::Region(slot)) if model.focus != slot => {
            model.focus = slot;
            model.dirty = true;
        }
        _ => {}
    }
}

/// A top-bar control pressed, by Enter, Space or a click.
fn press_top(model: &mut Model, stop: TopStop) {
    match stop {
        TopStop::Sources => model.dirty |= model.ui.toggle_sources(),
        TopStop::Command => set_command_open(model, true),
        TopStop::Pair => {
            model.dirty |= model.ui.open_tool_view(
                RuleToolView::Expose,
                ToolTarget {
                    pair: Some(PairRequest { port: None }),
                    ..ToolTarget::default()
                },
            );
        }
        TopStop::Ip => {
            let (ip, _) = top_bar::addresses(model);
            context_menu::copy(model, &ip);
        }
        TopStop::Port => {
            let (_, address) = top_bar::addresses(model);
            context_menu::copy(model, &address);
        }
        TopStop::Networks => toggle_networks(model),
        TopStop::Capturing => {
            if let Some(on) = capturing(model) {
                set_capturing(model, !on);
            }
        }
        TopStop::Clear => model.requests.push(HostRequest::ClearFlows(None)),
        TopStop::Capture => model.dirty |= model.ui.set_view(View::Capture),
    }
}

/// `TopBar::toggle_menu`.
fn toggle_networks(model: &mut Model) {
    if model.frame.menu.is_some() {
        context_menu::close(model);
        return;
    }
    // Networks come and go (a VPN switched on): look again before listing them.
    model.requests.push(HostRequest::GetStatus);
    let Some(items) = top_bar::network_items(model) else {
        return;
    };
    let below = model
        .frame
        .hit
        .rect(Target::Top(TopStop::Networks))
        .map_or(Position::new(0, 1), |r| Position::new(r.x, r.y + 1));
    context_menu::open(model, MenuOwner::Networks, below, items);
}

fn press_status(model: &mut Model, stop: StatusStop) {
    match stop {
        StatusStop::Follow => {
            let on = !model.ui.follow;
            model.dirty |= model.ui.set_follow(on);
        }
        // A rule screen's save button saves even without edits, as the app's does.
        StatusStop::Hint(Action::Save) if matches!(model.ui.view, View::Rule(_)) => {
            crate::screens::rules::save_from_hint(model)
        }
        StatusStop::Hint(action) => run(model, action),
        StatusStop::Update => model.dirty |= model.ui.open_dialog(Some(Dialog::Update)),
    }
}

fn capturing(model: &Model) -> Option<bool> {
    model.app.status.as_ref().map(|s| s.engine.capturing)
}

/// `AppModel::set_capturing`: the window shows it at once, the host is told.
fn set_capturing(model: &mut Model, on: bool) {
    model.requests.push(HostRequest::SetCapturing(on));
    model.dirty |= model.app.set_capturing(on);
}

/// `Frame::sync_command_bar`: the focus goes into the bar, and back to where it was when
/// it closes, unless what it ran put it elsewhere.
pub fn set_command_open(model: &mut Model, open: bool) {
    if open == model.ui.command_open {
        return;
    }
    if open {
        model.frame.before_command = Some(model.focus);
        model.focus = Focus::CommandBar;
    } else {
        let before = model.frame.before_command.take();
        if model.focus == Focus::CommandBar {
            model.focus = before.unwrap_or_else(|| tab_order::home(model.ui.view));
        }
    }
    super::command_bar::opened(model, open);
    model.dirty |= model.ui.set_command_open(open);
}

/// Runs an action of the table.
pub fn run(model: &mut Model, action: Action) {
    match action {
        Action::Quit => model.quit = true,
        Action::ToggleCommandBar => {
            if model.ui.dialog.is_none() {
                let open = !model.ui.command_open;
                set_command_open(model, open);
            }
        }
        // ⌘F: the trace's filter field is always there; the find row has to be shown
        // first. A code view's own find (WP8) takes the key before it gets here.
        Action::Find => {
            if model.ui.view == View::Capture {
                model.dirty |= model.ui.set_find_open(true);
            }
            model.focus_filter_text();
        }
        Action::ClearFlows => model.requests.push(HostRequest::ClearFlows(None)),
        Action::OpenSettings => {
            model.dirty |= model.ui.open_connect(Some(ConnectPart::Settings));
        }
        Action::Back => back(model),
        // ⌘N and ⌘S belong to the rule screens and Connect (WP11, WP18), which take them
        // while the focus is in them; from elsewhere (a bar, the menu) they reach the
        // view shown, by the view; on other views they do nothing.
        Action::NewRule => crate::screens::rules::new_rule(model),
        Action::Save => match model.ui.view {
            View::Rule(_) => crate::screens::rules::save(model),
            View::Connect => crate::screens::connect::save_action(model),
            _ => {}
        },
        // ⌥S, ⌥R, ⌥W, ⌥D: the verb for the focused flow (commands.rs).
        Action::MockFlow => commands::flow_verb(model, FlowVerb::Mock),
        Action::RedirectFlow => commands::flow_verb(model, FlowVerb::Redirect),
        Action::ScriptFlow => commands::flow_verb(model, FlowVerb::Script),
        Action::DiffFlow => commands::flow_verb(model, FlowVerb::Diff),
        Action::ToggleSources => choose_menu_item(model, "sources"),
        Action::ToolMock => choose_menu_item(model, "tool-mock"),
        Action::ToolRedirect => choose_menu_item(model, "tool-redirect"),
        Action::ToolScript => choose_menu_item(model, "tool-script"),
        Action::ToolExpose => choose_menu_item(model, "tool-expose"),
        Action::ToolDiff => choose_menu_item(model, "tool-diff"),
        Action::ToolTrace => choose_menu_item(model, "tool-trace"),
        Action::ToolConnect => choose_menu_item(model, "tool-connect"),
        Action::ShowCapture => choose_menu_item(model, "show-capture"),
        Action::ToggleCapturing => choose_menu_item(model, "capturing"),
        Action::FocusNext => tab_order::step(model, true),
        Action::FocusPrevious => tab_order::step(model, false),
        // `FlowTable::toggle_pause`.
        Action::TogglePause => {
            if let Some(on) = capturing(model) {
                set_capturing(model, !on);
            }
        }
        Action::RemoveSelected => {
            let ids = model.ui.selected().to_vec();
            flow_table::remove_flows(model, ids);
        }
        Action::NextDifference => crate::screens::diff::step(model, 1),
        Action::PreviousDifference => crate::screens::diff::step(model, -1),
        Action::StoreEdit | Action::StoreDelete | Action::StoreClear => {
            crate::screens::script::store::run(model, action)
        }
    }
}

/// Esc, one step back at a time: what is deeper (the dialog, a menu, the command bar)
/// has had its turn in `handle_key`. Out of a field first; then off a tool's view back to
/// capture; on capture, the selection goes.
fn back(model: &mut Model) {
    // The Store panel steps back itself: out of its editor or question, then shut.
    if crate::screens::script::store::back(model) {
        return;
    }
    if tab_order::typing(model) {
        // The find row's text field steps back itself (`find_row::handle_key`).
        model.focus = tab_order::home(model.ui.view);
        model.dirty = true;
    } else if model.ui.view != View::Capture {
        model.dirty |= model.ui.set_view(View::Capture);
    } else if !model.ui.selected().is_empty() {
        model.dirty |= model.ui.select([], None);
    }
}

/// `menu::choose` of the app: an item of the menu bar, by its id. The update dialog is
/// modal; the menu waits for it like the keys do.
pub fn choose_menu_item(model: &mut Model, id: &str) {
    if model.ui.dialog.is_some() {
        return;
    }
    let now = MenuContext::from(&context_menu::menu_state(model));
    match menu_action(id, &now) {
        None => {}
        Some(MenuAction::Key(key)) => match key {
            ',' => run(model, Action::OpenSettings),
            'n' => run(model, Action::NewRule),
            's' => run(model, Action::Save),
            'f' => run(model, Action::Find),
            'k' => run(model, Action::ToggleCommandBar),
            _ => {}
        },
        Some(MenuAction::Command(command)) => {
            // What the item opens is not for the command bar's line.
            set_command_open(model, false);
            run_command(model, command);
        }
    }
}

/// The commands of the menu bar's items: `run_command` of commands.rs (WP10).
pub fn run_command(model: &mut Model, command: Command) {
    commands::run_command(model, command, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ui::TOAST_TICKS;
    use crate::msg::Msg;
    use crate::views::test;
    use crate::widgets::test::{click_at, press, press_with, render, theme};
    use crossterm::event::{KeyCode, KeyModifiers};

    fn shot(model: &mut Model) -> String {
        let (w, h) = model.size;
        let t = theme();
        render(w, h, |f| draw(f, model, &t))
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

    #[test]
    fn breakpoints_by_columns() {
        assert_eq!(breakpoint(80), Breakpoint::Narrow);
        assert_eq!(breakpoint(99), Breakpoint::Narrow);
        assert_eq!(breakpoint(100), Breakpoint::Medium);
        assert_eq!(breakpoint(139), Breakpoint::Medium);
        assert_eq!(breakpoint(140), Breakpoint::Wide);
        let mut model = test::model(80, 24);
        assert_eq!(
            capture_layout(&model, 80),
            CaptureLayout {
                sources: false,
                inspector: Some(DetailLayout::Bottom)
            }
        );
        assert_eq!(
            capture_layout(&model, 120),
            CaptureLayout {
                sources: true,
                inspector: Some(DetailLayout::Right)
            }
        );
        let _ = model.ui.set_detail_layout(DetailLayout::Hidden);
        assert_eq!(capture_layout(&model, 80).inspector, None);
    }

    #[test]
    fn capture_at_80x24() {
        let mut model = test::model(80, 24);
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn capture_at_120x40() {
        let mut model = test::model(120, 40);
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn capture_at_200x60() {
        let mut model = test::model(200, 60);
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn a_screen_at_120x40_with_the_capture_link() {
        let mut model = test::model(120, 40);
        let _ = model.ui.set_view(View::Rule(RuleToolView::Mock));
        insta::assert_snapshot!(shot(&mut model));
    }

    #[test]
    fn the_command_bar_and_the_networks_menu_over_capture() {
        let mut model = test::model(120, 40);
        let _ = shot(&mut model);
        ctrl(&mut model, 'k');
        assert!(model.ui.command_open);
        insta::assert_snapshot!("command_bar", shot(&mut model));
        ctrl(&mut model, 'k');
        assert!(!model.ui.command_open);
        assert_eq!(model.focus, Focus::Flows);
        // The open bar asked for the store's keys, for `store <key>`.
        assert!(matches!(
            model.take_requests().as_slice(),
            [HostRequest::KvList]
        ));

        let at = model
            .frame
            .hit
            .rect(Target::Top(TopStop::Networks))
            .unwrap();
        send(&mut model, click_at(at.x, at.y));
        assert!(model.frame.menu.is_some());
        assert!(matches!(
            model.take_requests().as_slice(),
            [HostRequest::GetStatus]
        ));
        insta::assert_snapshot!("networks_menu", shot(&mut model));
        // A second press on `+1` closes it and does not open it again.
        send(&mut model, click_at(at.x, at.y));
        assert!(model.frame.menu.is_none());
        assert_eq!(model.focus, Focus::Flows);
    }

    #[test]
    fn the_esc_chain_goes_back_one_step_at_a_time() {
        let mut model = test::model(120, 40);
        let _ = model.ui.select([1], Some(1));
        let _ = model.ui.set_view(View::Trace);
        // Into the trace's filter field, then out of it, then off Trace, then the
        // selection goes.
        ctrl(&mut model, 'f');
        assert_eq!(model.focus, Focus::Screen(ScreenPart::TraceFilters));
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.focus, Focus::Screen(ScreenPart::TraceList));
        assert_eq!(model.ui.view, View::Trace);
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.ui.view, View::Capture);
        assert_eq!(model.focus, Focus::Flows);
        assert_eq!(model.ui.selected(), [1]);
        key(&mut model, KeyCode::Esc);
        assert!(model.ui.selected().is_empty());
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.ui.view, View::Capture);
    }

    #[test]
    fn esc_closes_the_menu_and_the_command_bar_before_anything_else() {
        let mut model = test::model(120, 40);
        let _ = shot(&mut model);
        let _ = model.ui.set_view(View::Diff);
        let _ = shot(&mut model);
        model.focus = Focus::TopBar(TopStop::Networks);
        key(&mut model, KeyCode::Enter);
        assert_eq!(model.focus, Focus::Popup);
        key(&mut model, KeyCode::Esc);
        assert!(model.frame.menu.is_none());
        assert_eq!(model.focus, Focus::TopBar(TopStop::Networks));
        assert_eq!(model.ui.view, View::Diff);

        ctrl(&mut model, 'k');
        key(&mut model, KeyCode::Esc);
        assert!(!model.ui.command_open);
        assert_eq!(model.ui.view, View::Diff);
        assert_eq!(model.focus, Focus::TopBar(TopStop::Networks));
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.ui.view, View::Capture);
    }

    #[test]
    fn esc_in_the_find_row_clears_it_and_closes_it() {
        let mut model = test::model(120, 40);
        ctrl(&mut model, 'f');
        assert!(model.ui.find_open);
        assert_eq!(model.focus, Focus::Find);
        let _ = model.ui.set_text_filter(|f| f.text = "cart".into());
        // In a field Alt+S is a character and Ctrl+Backspace edits.
        send(
            &mut model,
            press_with(KeyCode::Backspace, KeyModifiers::CONTROL),
        );
        assert!(model.take_requests().is_empty());
        key(&mut model, KeyCode::Esc);
        assert!(!model.ui.find_open);
        assert!(model.ui.filter.text.text.is_empty());
        assert_eq!(model.focus, Focus::Flows);
    }

    #[test]
    fn tab_walks_the_stops_and_shift_tab_walks_back() {
        let mut model = test::model(120, 40);
        // Without rules the live rules strip is one stop (its skipped hosts).
        model.app.rules = None;
        let stops = tab_order::stops(&model);
        let start = stops.iter().position(|s| *s == Focus::Flows).unwrap();
        for step in 1..=stops.len() {
            key(&mut model, KeyCode::Tab);
            assert_eq!(model.focus, stops[(start + step) % stops.len()]);
        }
        assert_eq!(model.focus, Focus::Flows);
        send(
            &mut model,
            press_with(KeyCode::BackTab, KeyModifiers::SHIFT),
        );
        assert_eq!(model.focus, stops[start - 1]);
    }

    #[test]
    fn space_pauses_from_the_table_and_the_bar_buttons_press() {
        let mut model = test::model(120, 40);
        key(&mut model, KeyCode::Char(' '));
        assert_eq!(capturing(&model), Some(false));
        assert!(matches!(
            model.take_requests().as_slice(),
            [HostRequest::SetCapturing(false)]
        ));
        model.focus = Focus::TopBar(TopStop::Capturing);
        key(&mut model, KeyCode::Char(' '));
        assert_eq!(capturing(&model), Some(true));
        model.focus = Focus::TopBar(TopStop::Clear);
        key(&mut model, KeyCode::Enter);
        ctrl(&mut model, 'h');
        let asked = model.take_requests();
        assert!(matches!(
            asked.as_slice(),
            [
                HostRequest::SetCapturing(true),
                HostRequest::ClearFlows(None),
                HostRequest::ClearFlows(None)
            ]
        ));
        model.focus = Focus::TopBar(TopStop::Port);
        key(&mut model, KeyCode::Enter);
        assert_eq!(
            model.ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Copied 192.168.1.20:9090")
        );
        for _ in 0..TOAST_TICKS {
            model.update(Msg::Tick);
        }
        assert!(model.ui.toast.is_none());
    }

    #[test]
    fn the_menu_accelerators_switch_views_and_a_click_focuses_a_region() {
        let mut model = test::model(120, 40);
        ctrl(&mut model, '1');
        assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
        assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
        ctrl(&mut model, '6');
        assert_eq!(model.ui.view, View::Trace);
        ctrl(&mut model, ',');
        assert_eq!(model.ui.view, View::Connect);
        assert_eq!(model.ui.connect_focus.part, Some(ConnectPart::Settings));
        ctrl(&mut model, '0');
        assert_eq!(model.ui.view, View::Capture);
        send(
            &mut model,
            press_with(
                KeyCode::Char('s'),
                KeyModifiers::CONTROL | KeyModifiers::ALT,
            ),
        );
        assert!(!model.ui.sources_visible);
        send(
            &mut model,
            press_with(
                KeyCode::Char('s'),
                KeyModifiers::CONTROL | KeyModifiers::ALT,
            ),
        );

        let _ = shot(&mut model);
        let sources = model
            .frame
            .hit
            .rect(Target::Region(Focus::Sources))
            .unwrap();
        // Below the rows: a click on a row opens it and leaves the focus (WP7).
        send(&mut model, click_at(sources.x + 2, sources.bottom() - 1));
        assert_eq!(model.focus, Focus::Sources);
        // The pair button opens Exposed ports with the pair panel asked for.
        let pair = model.frame.hit.rect(Target::Top(TopStop::Pair)).unwrap();
        send(&mut model, click_at(pair.x, pair.y));
        assert_eq!(model.ui.view, View::Rule(RuleToolView::Expose));
        // The screen took the request as it opened (WP11).
        assert!(crate::screens::rules::test::request(&model)
            .unwrap()
            .pair
            .is_some());
        // The `capture` link leads back.
        let _ = shot(&mut model);
        let back = model.frame.hit.rect(Target::Top(TopStop::Capture)).unwrap();
        send(&mut model, click_at(back.x + 1, back.y));
        assert_eq!(model.ui.view, View::Capture);
    }

    #[test]
    fn the_status_bar_follow_and_update_notice() {
        let mut model = test::model(200, 60);
        model.update.check = Some(reroute_host::update::UpdateCheck {
            current_version: "0.1.0".into(),
            latest_version: Some("9.9.9".into()),
            update_available: true,
            published_at: None,
            changelog: vec![],
            arch: "arm64".into(),
            download: None,
        });
        let out = shot(&mut model);
        assert!(out.contains("● Update to 9.9.9"));
        let follow = model
            .frame
            .hit
            .rect(Target::Status(StatusStop::Follow))
            .unwrap();
        send(&mut model, click_at(follow.x, follow.y));
        assert!(model.ui.follow);
        let update = model
            .frame
            .hit
            .rect(Target::Status(StatusStop::Update))
            .unwrap();
        send(&mut model, click_at(update.x + 3, update.y));
        assert_eq!(model.ui.dialog, Some(Dialog::Update));
        // The dialog is modal: ⌘K waits, Esc closes it.
        ctrl(&mut model, 'k');
        assert!(!model.ui.command_open);
        key(&mut model, KeyCode::Esc);
        assert_eq!(model.ui.dialog, None);
    }

    #[test]
    fn a_splitter_moves_with_the_arrows_and_the_mouse() {
        let mut model = test::model(120, 40);
        let _ = shot(&mut model);
        let before = model.frame.sources.size;
        model.focus = Focus::Splitter(Split::Sources);
        key(&mut model, KeyCode::Right);
        assert_eq!(model.frame.sources.size, before + 1);
        let line = model
            .frame
            .hit
            .rect(Target::Region(Focus::Splitter(Split::Sources)))
            .unwrap();
        let mouse = |kind, column| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row: line.y + 3,
                modifiers: KeyModifiers::NONE,
            })
        };
        send(
            &mut model,
            mouse(MouseEventKind::Down(MouseButton::Left), line.x),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Drag(MouseButton::Left), line.x + 5),
        );
        send(
            &mut model,
            mouse(MouseEventKind::Up(MouseButton::Left), line.x + 5),
        );
        assert_eq!(model.frame.sources.size, line.x + 5);
        assert!(!model.frame.sources.dragging);
    }

    #[test]
    fn ctrl_q_quits_from_inside_the_command_bar() {
        let mut model = test::model(120, 40);
        ctrl(&mut model, 'k');
        ctrl(&mut model, 'q');
        assert!(model.quit);
    }
}
