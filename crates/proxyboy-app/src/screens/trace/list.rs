//! `TraceList` of `src/features/trace/TraceList.tsx`: trace lines and flows in one list,
//! oldest first, in the order they happened. Rows have two heights (a line 34, a flow
//! 26), so the list is gpui-component's `v_virtual_list` (ARCHITECTURE.md §7).
//!
//! The rows (`useTraceRows` of derived.ts) are a memo owned here, as `FlowTable` owns the
//! visible flows; the screen's status bar reads their count.
//!
//! The list takes the keys of the flow table (arrows, ⌘A, Delete), which TraceList.tsx
//! handles the same way, through the `FlowTable` key context; Enter opens a flow.

use std::rc::Rc;

use gpui::{
    div, point, prelude::*, px, size, App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Point, Role, ScrollStrategy, SharedString, Size,
    Subscription, Window,
};
use gpui_base::SelectableText;
use gpui_component::scroll::Scrollbar;
use gpui_component::{v_virtual_list, VirtualListScrollHandle};
use proxyboy_core::flow::FlowState;
use proxyboy_core::{FlowSummary, TraceLine};

use super::rows::{line_order, tool_name, trace_rows, TraceRow};
use crate::assets;
use crate::bridge;
use crate::model::app::AppModel;
use crate::model::flows::Flows;
use crate::model::ui::{TraceFilter, Ui};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::context_menu::{ContextMenu, MenuEntry, MenuItem};
use crate::views::flow_table::{
    control_held, ExtendNext, ExtendPrevious, RemoveSelected, SelectAll, SelectNext,
    SelectPrevious, TogglePause,
};
use crate::widgets::level_badge::{level_color, level_name};
use crate::widgets::reveal::reveal;
use crate::widgets::status_color::status_color;
use crate::widgets::tag::tag;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::format::{format_clock_local, format_duration};
use proxyboy_logic::platform::THIS_MACHINE;
use proxyboy_logic::trace_addresses::local_trace_url;
use proxyboy_logic::trace_copy::{copied_message, line_json};

const LINE_HEIGHT: f32 = 34.;
const FLOW_HEIGHT: f32 = 26.;
/// The card's padding above the first row and below the last.
const PAD: f32 = 6.;
/// `min-w-[520px]`.
const MIN_WIDTH: f32 = 520.;

fn height_of(row: TraceRow) -> f32 {
    if row.is_line() {
        LINE_HEIGHT
    } else {
        FLOW_HEIGHT
    }
}

/// `copyText` of copy.ts: gpui's clipboard reports no failure, so it is always copied.
pub fn copy_text(ui: &Entity<Ui>, text: String, what: &str, cx: &mut App) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
    let message = copied_message(what);
    ui.update(cx, |ui, cx| ui.show_toast(message, cx));
}

/// `LineTag`: an outlined chip, the tag an app gave its line.
pub fn line_tag(tag: &str, t: &Tokens) -> gpui::Div {
    // `shrink-0 rounded-[3px] border border-strong px-1.5 font-mono text-[11px]
    // whitespace-nowrap text-muted`
    div()
        .flex_none()
        .rounded(px(3.))
        .border_1()
        .border_color(t.strong)
        .px(px(6.))
        .font_family(assets::MONO)
        .text_size(px(11.))
        .whitespace_nowrap()
        .text_color(t.muted)
        .child(SharedString::from(tag.to_string()))
}

/// `FlowCode`: a flow's code as capture shows it: pending is an ellipsis, a failure is ERR
/// with its reason on hover.
pub fn flow_code(
    flow: &FlowSummary,
    id: impl Into<gpui::ElementId>,
    t: &Tokens,
) -> gpui::Stateful<gpui::Div> {
    let base = div().id(id).flex_none();
    if flow.state == FlowState::Failed {
        return base
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.err)
            .when_some(flow.error.clone(), |this, error| {
                this.tooltip(tooltip(error))
            })
            .child("ERR");
    }
    let look = status_color(flow.status, t);
    base.text_color(look.color)
        .font_weight(look.weight)
        .child(SharedString::from(
            flow.status.map_or("…".to_string(), |s| s.to_string()),
        ))
}

/// The effects' dependencies (`[lastId, follow]`), compared with what they last ran for.
#[derive(Clone, Copy, PartialEq)]
struct FollowDeps {
    last_id: Option<u64>,
    follow: bool,
}

pub struct TraceList {
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    ui: Entity<Ui>,
    focus: FocusHandle,
    scroll: VirtualListScrollHandle,
    /// `useTraceRows`, and what it was computed for.
    rows: Rc<Vec<TraceRow>>,
    sizes: Rc<Vec<Size<Pixels>>>,
    rows_key: Option<(u64, u64, TraceFilter)>,
    /// How many of the rows are trace lines, for the status bar.
    shown_lines: usize,
    /// The lines in arrival order, and the `trace_version` they were sorted for.
    lines: Vec<u64>,
    lines_version: Option<u64>,
    follow_deps: Option<FollowDeps>,
    /// The focused id the scroll-into-view effect last ran for.
    seen_focus: Option<Option<u64>>,
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

impl TraceList {
    pub fn new(
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        ui: Entity<Ui>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _subscriptions = vec![
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&flows, |this, _, cx| {
                this.refresh(cx);
                cx.notify();
            }),
            cx.observe(&ui, |this, _, cx| {
                this.refresh(cx);
                cx.notify();
            }),
        ];
        let mut list = Self {
            app,
            flows,
            ui,
            // `tabIndex={0}`: the grid is in the tab order.
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            scroll: VirtualListScrollHandle::new(),
            rows: Rc::default(),
            sizes: Rc::default(),
            rows_key: None,
            shown_lines: 0,
            lines: Vec::new(),
            lines_version: None,
            follow_deps: None,
            seen_focus: None,
            menu: None,
            _subscriptions,
        };
        list.refresh(cx);
        list
    }

    /// How many trace lines pass the filter (the status bar's "shown").
    pub fn shown_lines(&self) -> usize {
        self.shown_lines
    }

    /// Brings the rows up to date and runs the effects of the TSX: follow what arrives,
    /// and bring a row selected from elsewhere into view.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        // `atBottom` is measured as the list was before the new rows (`onScroll`); a new
        // list starts there.
        let at_bottom = self.follow_deps.is_none() || self.at_bottom();
        {
            let flows = self.flows.read(cx);
            let filter = self.ui.read(cx).trace_filter.clone();
            if self.lines_version != Some(flows.trace_version) {
                self.lines_version = Some(flows.trace_version);
                self.lines = line_order(&flows.trace_lines);
            }
            let key = (flows.version, flows.trace_version, filter);
            if self.rows_key.as_ref() != Some(&key) {
                let rows = trace_rows(flows, &self.lines, &key.2);
                self.sizes = Rc::new(
                    rows.iter()
                        .map(|row| size(px(0.), px(height_of(*row))))
                        .collect(),
                );
                self.shown_lines = rows.iter().filter(|row| row.is_line()).count();
                self.rows = Rc::new(rows);
                self.rows_key = Some(key);
            }
        }

        // Follow what arrives: always while follow is on, otherwise only while parked at
        // the bottom.
        let follow = self.ui.read(cx).follow;
        let deps = FollowDeps {
            last_id: self.rows.last().map(|row| row.id()),
            follow,
        };
        if self.follow_deps != Some(deps) {
            self.follow_deps = Some(deps);
            if let Some(last) = deps.last_id {
                if follow {
                    self.ui
                        .update(cx, |ui, cx| ui.select([last], Some(last), cx));
                }
                if follow || at_bottom {
                    self.scroll
                        .scroll_to_item(self.rows.len() - 1, ScrollStrategy::Bottom);
                }
            }
        }

        // A row selected from elsewhere (the detail's link, the command bar) is brought
        // into view.
        let (focused, follow) = {
            let ui = self.ui.read(cx);
            (ui.focused_id, ui.follow)
        };
        if self.seen_focus != Some(focused) {
            self.seen_focus = Some(focused);
            if !follow {
                if let Some(index) = focused.and_then(|id| self.index_of(id)) {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                }
            }
        }
    }

    fn at_bottom(&self) -> bool {
        let max = self.scroll.max_offset().y;
        let top = -self.scroll.offset().y;
        max - top < px(LINE_HEIGHT * 2.)
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|row| row.id() == id)
    }

    fn select(&self, ids: Vec<u64>, focused: Option<u64>, cx: &mut Context<Self>) {
        self.ui.update(cx, |ui, cx| ui.select(ids, focused, cx));
    }

    fn row_mouse_down(
        &mut self,
        row: TraceRow,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let id = row.id();
        let (focused, follow, mut selected) = {
            let ui = self.ui.read(cx);
            (ui.focused_id, ui.follow, ui.selected().to_vec())
        };
        let modifiers = event.modifiers;
        let mut done = false;
        if modifiers.shift {
            if let Some(anchor) = focused {
                if let (Some(from), Some(to)) = (self.index_of(anchor), self.index_of(id)) {
                    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
                    let ids = self.rows[lo..=hi].iter().map(|r| r.id()).collect();
                    self.select(ids, Some(anchor), cx);
                    done = true;
                }
            }
        }
        if !done && (modifiers.platform || modifiers.control) {
            toggle(&mut selected, id);
            self.select(selected, Some(id), cx);
            done = true;
        }
        if !done {
            if follow {
                self.ui.update(cx, |ui, cx| ui.set_follow(false, cx));
            }
            self.select(vec![id], Some(id), cx);
        }
        // `onDoubleClick`: a flow opens in capture.
        if event.click_count == 2 {
            if let TraceRow::Request(id) = row {
                self.ui.update(cx, |ui, cx| ui.open_flow(id, cx));
            }
        }
    }

    fn row_context_menu(
        &mut self,
        row: TraceRow,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let id = row.id();
        // On macOS gpui turns a Ctrl-click into a right click and drops Ctrl from the
        // event. The web view saw both: the press with Ctrl toggles the row, then the
        // menu opens for the selection as it now stands.
        if control_held() {
            let mut selected = self.ui.read(cx).selected().to_vec();
            toggle(&mut selected, id);
            self.select(selected, Some(id), cx);
        }
        let mut ids = self.ui.read(cx).selected().to_vec();
        if !ids.contains(&id) {
            ids = vec![id];
            self.select(ids.clone(), Some(id), cx);
        }

        let mut items: Vec<MenuItem> = Vec::new();
        let flows = self.flows.read(cx);
        match row {
            TraceRow::Line(_) => {
                let Some(line) = flows.trace_lines.get(&id).cloned() else {
                    return;
                };
                let (ui, message) = (self.ui.clone(), line.message.clone());
                items.push(
                    MenuEntry::new("Copy message", move |_, cx| {
                        copy_text(&ui, message.clone(), "Message", cx)
                    })
                    .into(),
                );
                let (ui, json) = (self.ui.clone(), line_json(&line));
                items.push(
                    MenuEntry::new("Copy as JSON", move |_, cx| {
                        copy_text(&ui, json.clone(), "Trace line", cx)
                    })
                    .into(),
                );
            }
            TraceRow::Request(_) => {
                let Some(url) = flows.by_id.get(&id).map(|flow| flow.url.clone()) else {
                    return;
                };
                let ui = self.ui.clone();
                items.push(
                    MenuEntry::new("Copy URL", move |_, cx| {
                        copy_text(&ui, url.clone(), "URL", cx)
                    })
                    .into(),
                );
                let ui = self.ui.clone();
                items.push(
                    MenuEntry::new("Open in capture", move |_, cx| {
                        ui.update(cx, |ui, cx| ui.open_flow(id, cx))
                    })
                    .hint("↩")
                    .into(),
                );
            }
        }
        items.push(MenuItem::Separator);
        let label = if ids.len() > 1 {
            format!("Delete {} rows", ids.len())
        } else {
            "Delete".to_string()
        };
        let ui = self.ui.clone();
        items.push(
            MenuEntry::new(label, move |_, cx| remove(&ui, ids.clone(), cx))
                .hint("⌫")
                .danger()
                .into(),
        );
        self.open_menu(event.position, items, window, cx);
    }

    fn open_menu(
        &mut self,
        position: Point<Pixels>,
        items: Vec<MenuItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = ContextMenu::open(position, items, window, cx);
        let subscription = cx.subscribe(&menu, |this, menu, _: &gpui::DismissEvent, cx| {
            if this.menu.as_ref().is_some_and(|(open, _)| *open == menu) {
                this.menu = None;
                cx.notify();
            }
        });
        self.menu = Some((menu, subscription));
        cx.notify();
    }

    fn move_selection(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let (focused, follow, selected) = {
            let ui = self.ui.read(cx);
            (ui.focused_id, ui.follow, ui.selected().to_vec())
        };
        let next = match focused.and_then(|id| self.index_of(id)) {
            None => 0,
            Some(at) if down => (at + 1).min(self.rows.len() - 1),
            Some(at) => at.saturating_sub(1),
        };
        let id = self.rows[next].id();
        if follow {
            self.ui.update(cx, |ui, cx| ui.set_follow(false, cx));
        }
        if extend {
            let mut ids = selected;
            if !ids.contains(&id) {
                ids.push(id);
            }
            self.select(ids, Some(id), cx);
        } else {
            self.select(vec![id], Some(id), cx);
        }
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let focused = self.ui.read(cx).focused_id;
        let ids = self.rows.iter().map(|row| row.id()).collect();
        self.select(ids, focused, cx);
    }

    fn remove_selected(&mut self, _: &RemoveSelected, _: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ui.read(cx).selected().to_vec();
        remove(&self.ui, ids, cx);
    }

    /// Scrolls by pages, as a browser scrolls a focused `overflow-auto` element. WebKit's
    /// page step: 87.5% of the height, or all of it but 40px, whichever is more.
    fn scroll_by_pages(&mut self, pages: f32, cx: &mut Context<Self>) {
        let height = self.scroll.bounds().size.height;
        let step = (height * 0.875).max(height - px(40.)).max(px(1.));
        let max = self.scroll.max_offset().y;
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - step * pages).min(px(0.)).max(-max);
        self.scroll.set_offset(offset);
        cx.notify();
    }

    fn scroll_to_edge(&mut self, end: bool, cx: &mut Context<Self>) {
        let mut offset = self.scroll.offset();
        offset.y = if end {
            -self.scroll.max_offset().y
        } else {
            px(0.)
        };
        self.scroll.set_offset(offset);
        cx.notify();
    }

    /// Space is bound to the flow table's pause, which Trace does not have: the action
    /// is passed on, and `key_down` scrolls instead.
    fn space(&mut self, _: &TogglePause, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }

    /// Enter opens the focused row in capture when it is a flow; Space and the page keys
    /// scroll as the browser scrolls the grid.
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "pagedown" => return self.scroll_by_pages(1., cx),
            "pageup" => return self.scroll_by_pages(-1., cx),
            "home" => return self.scroll_to_edge(false, cx),
            "end" => return self.scroll_to_edge(true, cx),
            // TraceList.tsx handles no Space, so the browser scrolls the grid: a page
            // down, with Shift a page up.
            "space" => {
                let up = event.keystroke.modifiers.shift;
                return self.scroll_by_pages(if up { -1. } else { 1. }, cx);
            }
            "enter" => {}
            _ => return,
        }
        let Some(id) = self.ui.read(cx).focused_id else {
            return;
        };
        if self.flows.read(cx).by_id.contains_key(&id) {
            cx.stop_propagation();
            self.ui.update(cx, |ui, cx| ui.open_flow(id, cx));
        }
    }

    fn empty(&self, t: &Tokens, cx: &App) -> gpui::AnyElement {
        let flows = self.flows.read(cx);
        let nothing_captured = flows.order.is_empty() && flows.trace_lines.is_empty();
        let port = self
            .app
            .read(cx)
            .status
            .as_ref()
            .map_or(9090, |status| status.engine.port);
        // `flex h-full items-center justify-center p-6 text-center text-[13px] text-faint`
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .text_center()
            .text_size(px(13.))
            .text_color(t.faint)
            .map(|this| {
                if nothing_captured {
                    let command = format!("curl -d 'checkout started' {}", local_trace_url(port));
                    this.child(
                        // `flex max-w-[460px] flex-col items-center gap-3`
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(12.))
                            .max_w(px(460.))
                            .child(format!(
                                "Nothing captured yet. Flows appear here as they are captured, with the lines your app sends between them. Try one from {THIS_MACHINE}:"
                            ))
                            .child(
                                // `selectable rounded-[5px] border border-line bg-bg
                                // px-2.5 py-1.5 font-mono text-[12px] text-fg`
                                div()
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(t.line)
                                    .bg(t.bg)
                                    .px(px(10.))
                                    .py(px(6.))
                                    .font_family(assets::MONO)
                                    .text_size(px(12.))
                                    .text_color(t.fg)
                                    .child(
                                        SelectableText::new("trace-try-curl", command)
                                            .selection_color(t.wire_bg),
                                    ),
                            ),
                    )
                } else {
                    this.child("Nothing matches. Choose other levels or tags, or change the text.")
                }
            })
            .into_any_element()
    }
}

fn toggle(ids: &mut Vec<u64>, id: u64) {
    match ids.iter().position(|other| *other == id) {
        Some(at) => {
            ids.remove(at);
        }
        None => ids.push(id),
    }
}

/// `removeSelected`: flows and trace lines share one id sequence, so one call removes
/// either; then nothing is selected.
fn remove(ui: &Entity<Ui>, ids: Vec<u64>, cx: &mut App) {
    if ids.is_empty() {
        return;
    }
    bridge::host(cx).clear_flows(Some(ids));
    ui.update(cx, |ui, cx| ui.select([], None, cx));
}

/// What a line row shows between its time and its (empty) duration.
fn line_cells(line: &TraceLine, t: &Tokens) -> gpui::Div {
    // `flex min-w-0 items-center gap-2.5`
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .child(
            // `w-10 shrink-0 font-semibold`, in the level's colour.
            div()
                .w(px(40.))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(level_color(line.level, t))
                .child(level_name(line.level)),
        )
        .children(line.tag.as_deref().map(|tag| line_tag(tag, t)))
        .child(
            // One line here; the detail beside the list shows the message in full.
            // `truncate font-sans text-[13px] font-medium text-fg`
            div()
                .min_w_0()
                .truncate()
                .font_family(assets::SANS)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.fg)
                .child(SharedString::from(first_line(&line.message))),
        )
}

/// A truncated cell shows one line, as CSS shows a message with newlines collapsed.
fn first_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn flow_cells(flow: &FlowSummary, t: &Tokens) -> gpui::Div {
    let failed = flow.state == FlowState::Failed;
    // `flex min-w-0 items-center gap-2.5 pl-[50px] text-muted`
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .pl(px(50.))
        .text_color(t.muted)
        .child(
            div()
                .min_w(px(38.))
                .flex_none()
                .child(SharedString::from(flow.method.clone())),
        )
        .child(flow_code(flow, ("trace-row-code", flow.id), t).w(px(28.)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .when(failed, |this| this.text_color(t.err))
                .child(SharedString::from(format!("{}{}", flow.host, flow.path))),
        )
        .children(flow.tags.iter().map(|t| tag(tool_name(*t))))
}

impl Render for TraceList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let rows = self.rows.clone();

        let body = if rows.is_empty() {
            self.empty(&t, cx)
        } else {
            let this = cx.entity();
            let list = v_virtual_list(
                this,
                "trace-rows",
                self.sizes.clone(),
                move |list, range, _, cx| {
                    let t = cx.tokens().clone();
                    let flows = list.flows.read(cx);
                    let ui = list.ui.read(cx);
                    let entity = cx.entity().downgrade();
                    range
                        .map(|index| {
                            let row = list.rows[index];
                            let selected = ui.is_selected(row.id());
                            let (time, middle, duration) = match row {
                                TraceRow::Line(id) => match flows.trace_lines.get(&id) {
                                    Some(line) => (
                                        format_clock_local(line.time),
                                        line_cells(line, &t),
                                        String::new(),
                                    ),
                                    None => (String::new(), div(), String::new()),
                                },
                                TraceRow::Request(id) => match flows.by_id.get(&id) {
                                    Some(flow) => (
                                        format_clock_local(flow.started_at),
                                        flow_cells(flow, &t),
                                        format_duration(flow.duration_ms),
                                    ),
                                    None => (String::new(), div(), String::new()),
                                },
                            };
                            let (down, menu) = (entity.clone(), entity.clone());
                            // `grid grid-cols-[40px_100px_minmax(0,1fr)_auto] items-center
                            // gap-x-3 px-3.5`; selected `bg-select`, a line `bg-stripe
                            // hover:bg-hover`, a flow `hover:bg-hover`.
                            div()
                                .id(("trace-row", row.id()))
                                .role(Role::Row)
                                .aria_row_index(index + 1)
                                .aria_selected(selected)
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .px(px(14.))
                                .h(px(height_of(row)))
                                .w_full()
                                .min_w(px(MIN_WIDTH))
                                .map(|this| {
                                    if selected {
                                        this.bg(t.select)
                                    } else if row.is_line() {
                                        this.bg(t.stripe).hover(|s| s.bg(t.hover))
                                    } else {
                                        this.hover(|s| s.bg(t.hover))
                                    }
                                })
                                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                    let _ = down.update(cx, |list, cx| {
                                        list.row_mouse_down(row, event, window, cx)
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                                    let _ = menu.update(cx, |list, cx| {
                                        list.row_context_menu(row, event, window, cx)
                                    });
                                })
                                .child(
                                    div()
                                        .w(px(40.))
                                        .flex_none()
                                        .truncate()
                                        .text_color(t.faint)
                                        .child(SharedString::from(row.id().to_string())),
                                )
                                .child(
                                    div()
                                        .w(px(100.))
                                        .flex_none()
                                        .truncate()
                                        .text_color(t.faint)
                                        .child(SharedString::from(time)),
                                )
                                .child(middle)
                                .child(
                                    div()
                                        .flex_none()
                                        .text_right()
                                        .text_color(t.faint)
                                        .child(SharedString::from(duration)),
                                )
                        })
                        .collect::<Vec<_>>()
                },
            )
            .track_scroll(&self.scroll)
            .py(px(PAD))
            .font_family(assets::MONO)
            .text_size(px(12.));
            div()
                .relative()
                .size_full()
                .child(list)
                .child(Scrollbar::vertical(&self.scroll))
                .into_any_element()
        };

        // `flex h-full min-h-0 min-w-0 flex-col overflow-hidden rounded-lg border
        // border-line bg-panel`
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .child(
                // `role="grid" aria-label="Trace lines and flows" tabIndex={0}`,
                // `focus-visible:shadow-[inset_0_0_0_1px_var(--color-wire)]`
                reveal(
                    &self.focus,
                    div()
                        .id("trace-list")
                        .debug_selector(|| "trace-list".into())
                        .role(Role::Grid)
                        .aria_label("Trace lines and flows")
                        .aria_row_count(rows.len())
                        .key_context("FlowTable TraceList")
                        .track_focus(&self.focus)
                        .on_action(cx.listener(|this, _: &SelectNext, _, cx| {
                            this.move_selection(true, false, cx)
                        }))
                        .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| {
                            this.move_selection(false, false, cx)
                        }))
                        .on_action(cx.listener(|this, _: &ExtendNext, _, cx| {
                            this.move_selection(true, true, cx)
                        }))
                        .on_action(cx.listener(|this, _: &ExtendPrevious, _, cx| {
                            this.move_selection(false, true, cx)
                        }))
                        .on_action(cx.listener(Self::select_all))
                        .on_action(cx.listener(Self::space))
                        .on_action(cx.listener(Self::remove_selected))
                        .on_key_down(cx.listener(Self::key_down))
                        .flex_1()
                        .min_h_0()
                        .rounded(px(8.))
                        .focus_visible(|s| {
                            s.shadow(vec![gpui::BoxShadow {
                                color: t.wire,
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(0.),
                                spread_radius: px(1.),
                                inset: true,
                            }])
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
                        )
                        .child(body),
                ),
            )
            .children(self.menu.as_ref().map(|(menu, _)| menu.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use proxyboy_core::flow::{FlowEvent, FlowSource};
    use proxyboy_core::TraceLevel;

    use crate::model::ui::View;

    fn flow(id: u64) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: format!("http://a.test/{id}"),
            scheme: "http".into(),
            host: "a.test".into(),
            path: format!("/{id}"),
            client: "curl".into(),
            client_addr: "127.0.0.1:1".into(),
            status: Some(200),
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: Some(5),
            request_size: 0,
            response_size: None,
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: vec![],
            is_websocket: false,
            error: None,
        }
    }

    fn line(id: u64) -> TraceLine {
        TraceLine {
            id,
            time: 0,
            level: TraceLevel::Info,
            tag: None,
            message: format!("line {id}"),
            data: None,
            client: "app".into(),
            client_addr: "127.0.0.1:2".into(),
        }
    }

    /// A list of lines 1 and 3 and flows 2 and 4, on the Trace screen.
    fn setup(
        cx: &mut TestAppContext,
        extra_lines: u64,
    ) -> (Entity<TraceList>, Entity<Ui>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let ui = cx.new(Ui::new);
        ui.update(cx, |ui, cx| ui.set_view(View::Trace, cx));
        let app = cx.new(|_| AppModel::default());
        let flows = cx.new(|_| Flows::default());
        flows.update(cx, |flows, _| {
            flows.apply(vec![
                FlowEvent::Upsert {
                    flows: vec![flow(2), flow(4)],
                },
                FlowEvent::TraceLines {
                    lines: [1, 3]
                        .into_iter()
                        .chain((0..extra_lines).map(|n| 10 + n))
                        .map(line)
                        .collect(),
                },
            ])
        });
        let (list, cx) = cx.add_window_view(|_, cx| TraceList::new(app, flows, ui.clone(), cx));
        cx.run_until_parked();
        (list, ui, cx)
    }

    /// The middle of row `index`: the card's border, the list's padding, then the rows
    /// (lines 34px, flows 26px).
    fn row_at(index: usize) -> Point<Pixels> {
        let heights = [LINE_HEIGHT, FLOW_HEIGHT, LINE_HEIGHT, FLOW_HEIGHT];
        let top: f32 = 1. + PAD + heights[..index].iter().sum::<f32>();
        gpui::point(px(300.), px(top + heights[index] / 2.))
    }

    fn selection(ui: &Entity<Ui>, cx: &mut VisualTestContext) -> (Vec<u64>, Option<u64>) {
        ui.read_with(cx, |ui, _| (ui.selected().to_vec(), ui.focused_id))
    }

    fn press(
        cx: &mut VisualTestContext,
        at: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
        clicks: usize,
    ) {
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers,
            button,
            click_count: clicks,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            modifiers,
            button,
            click_count: clicks,
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn clicks_select_as_the_tsx_does(cx: &mut TestAppContext) {
        let (_, ui, cx) = setup(cx, 0);
        let none = Modifiers::default();
        press(cx, row_at(1), MouseButton::Left, none, 1);
        assert_eq!(selection(&ui, cx), (vec![2], Some(2)));

        // ⌘ adds a row and focuses it; ⌘ again takes it away.
        let command = Modifiers {
            platform: true,
            ..Modifiers::default()
        };
        press(cx, row_at(3), MouseButton::Left, command, 1);
        assert_eq!(selection(&ui, cx), (vec![2, 4], Some(4)));
        press(cx, row_at(1), MouseButton::Left, command, 1);
        assert_eq!(selection(&ui, cx), (vec![4], Some(2)));

        // Shift selects from the focused row to this one, and keeps the focus.
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        press(cx, row_at(3), MouseButton::Left, shift, 1);
        assert_eq!(selection(&ui, cx), (vec![2, 3, 4], Some(2)));
    }

    #[gpui::test]
    fn a_double_click_opens_a_flow_but_not_a_line(cx: &mut TestAppContext) {
        let (_, ui, cx) = setup(cx, 0);
        press(cx, row_at(0), MouseButton::Left, Modifiers::default(), 2);
        assert_eq!(ui.read_with(cx, |ui, _| ui.view), View::Trace);
        press(cx, row_at(1), MouseButton::Left, Modifiers::default(), 2);
        assert_eq!(ui.read_with(cx, |ui, _| ui.view), View::Capture);
        assert_eq!(selection(&ui, cx), (vec![2], Some(2)));
    }

    #[gpui::test]
    fn a_right_click_selects_the_row_and_opens_its_menu(cx: &mut TestAppContext) {
        let (list, ui, cx) = setup(cx, 0);
        press(cx, row_at(2), MouseButton::Right, Modifiers::default(), 1);
        assert_eq!(selection(&ui, cx), (vec![3], Some(3)));
        assert!(list.read_with(cx, |list, _| list.menu.is_some()));
    }

    #[gpui::test]
    fn arrows_move_and_enter_opens_the_focused_flow(cx: &mut TestAppContext) {
        let (_, ui, cx) = setup(cx, 0);
        press(cx, row_at(0), MouseButton::Left, Modifiers::default(), 1);
        cx.simulate_keystrokes("down down");
        assert_eq!(selection(&ui, cx), (vec![3], Some(3)));
        // Enter on a line does nothing.
        cx.simulate_keystrokes("enter");
        assert_eq!(ui.read_with(cx, |ui, _| ui.view), View::Trace);
        cx.simulate_keystrokes("shift-down");
        assert_eq!(selection(&ui, cx), (vec![3, 4], Some(4)));
        cx.simulate_keystrokes("enter");
        assert_eq!(ui.read_with(cx, |ui, _| ui.view), View::Capture);
        assert_eq!(selection(&ui, cx), (vec![4], Some(4)));
    }

    #[gpui::test]
    fn space_and_the_page_keys_scroll_the_list(cx: &mut TestAppContext) {
        let (list, _, cx) = setup(cx, 300);
        let offset =
            |cx: &mut VisualTestContext| list.read_with(cx, |list, _| list.scroll.offset().y);
        // A new list starts at its end.
        let end = offset(cx);
        assert!(end < px(0.));
        // The keys reach the list once it has the focus, as the grid's in the TSX.
        cx.simulate_keystrokes("home");
        assert_eq!(offset(cx), end);
        press(cx, row_at(0), MouseButton::Left, Modifiers::default(), 1);
        assert_eq!(offset(cx), end);
        cx.simulate_keystrokes("home");
        assert_eq!(offset(cx), px(0.));
        cx.simulate_keystrokes("space");
        let one_page = offset(cx);
        assert!(one_page < px(0.));
        cx.simulate_keystrokes("shift-space");
        assert_eq!(offset(cx), px(0.));
        cx.simulate_keystrokes("pagedown pagedown pageup");
        assert_eq!(offset(cx), one_page);
        cx.simulate_keystrokes("end");
        assert_eq!(offset(cx), end);
    }
}
