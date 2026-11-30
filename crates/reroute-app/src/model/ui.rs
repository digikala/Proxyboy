//! `Ui`: ported from `src/store/ui.ts`. What is on screen: the view, selection, filters,
//! layout, the dialog and the toast. The theme is not here: it is the gpui global
//! `theme::AppTheme` (ARCHITECTURE.md §4); `set_theme` and `toggle_theme` below apply it
//! and save the choice as ui.ts does.
//!
//! A screen's request (`tool_request`, `connect_focus`) is kept as state, as in ui.ts, so
//! a screen that is built after the request still finds it; the screen takes it.

// The views of WP8 on call what the frame does not yet.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, BorrowAppContext as _, Context, EventEmitter, SharedString, Task};

use crate::prefs::{read_stored, write_stored};
use crate::theme::{self, choice, AppTheme, ThemeBase, ThemeChoice, ThemeId};
use reroute_core::rules::{MockRule, RedirectRule, ScriptRule};
use reroute_core::TraceLevel;
use reroute_logic::filters::{
    FilterState, ProtocolFilter, Scope, StatusFilter, TextField, TextFilter, TextOp, TypeFilter,
    EMPTY_SCOPE,
};
use reroute_logic::pins::PinnedSort;

/// The one modal left: every tool is a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    Update,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetailLayout {
    Bottom,
    #[default]
    Right,
    Hidden,
}

/// The tools whose screen is a list of rules with an editor beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleToolView {
    Mock,
    Redirect,
    Script,
    Expose,
}

/// What fills the window between the top bar and the status bar: capture (the home
/// view), or a tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Capture,
    Trace,
    Diff,
    Connect,
    Rule(RuleToolView),
}

/// A part of the Connect screen that can be scrolled to and brought into focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectPart {
    Mac,
    Android,
    Ios,
    Agents,
    Settings,
    Skip,
}

/// A rule that is not saved yet, handed to its tool's screen to be edited: what a flow
/// action makes.
#[derive(Clone, Debug)]
pub enum ToolDraft {
    Mock {
        rule: MockRule,
        /// What the mock's file will hold.
        content: String,
    },
    Redirect {
        rule: RedirectRule,
    },
    Script {
        rule: ScriptRule,
    },
}

/// What a tool's screen is asked to show: one of its rules, or a new one. ui.ts's `seq`
/// is not needed: the request is an event the screen takes (ARCHITECTURE.md §4).
#[derive(Clone, Debug)]
pub struct ToolRequest {
    pub tool: RuleToolView,
    pub rule_id: Option<String>,
    pub draft: Option<ToolDraft>,
    /// Exposed ports only: bring the pair panel into focus, for this local port when one
    /// is named.
    pub pair: Option<PairRequest>,
}

/// `pair: { port: number | null }` of `ToolRequest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairRequest {
    pub port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TraceFilter {
    /// Rows must contain this text: a trace line's message, tag or data, or a request's URL.
    pub text: String,
    /// Trace levels to show; empty shows all.
    pub levels: Vec<TraceLevel>,
    /// Tags to show; empty shows all.
    pub tags: Vec<String>,
    pub show_requests: bool,
}

impl Default for TraceFilter {
    fn default() -> Self {
        Self {
            text: String::new(),
            levels: Vec::new(),
            tags: Vec::new(),
            show_requests: true,
        }
    }
}

/// The toast's time on screen (ui.ts `showToast`).
pub const TOAST_MS: u64 = 2600;

impl View {
    /// The verb of the view, as the command field's tag shows it.
    pub fn name(self) -> &'static str {
        match self {
            View::Capture => "capture",
            View::Trace => "trace",
            View::Diff => "diff",
            View::Connect => "connect",
            View::Rule(tool) => tool.name(),
        }
    }
}

impl RuleToolView {
    pub fn name(self) -> &'static str {
        match self {
            RuleToolView::Mock => "mock",
            RuleToolView::Redirect => "redirect",
            RuleToolView::Script => "script",
            RuleToolView::Expose => "expose",
        }
    }
}

/// `connectFocus`: the part of Connect to bring into view; `seq` tells two requests for
/// the same part apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectFocus {
    pub part: Option<ConnectPart>,
    pub seq: u64,
}

/// What `open_tool_view` is given besides the tool (ui.ts `target`).
#[derive(Clone, Debug, Default)]
pub struct ToolTarget {
    pub rule_id: Option<String>,
    pub draft: Option<ToolDraft>,
    pub pair: Option<PairRequest>,
}

/// What would leave a screen with unsaved edits, handed to that screen to run once they
/// are settled.
pub type Proceed = Box<dyn FnOnce(&mut App)>;
/// Set by a screen while it holds unsaved edits (ui.ts `leaveGuard`).
pub type LeaveGuard = Rc<dyn Fn(Proceed, &mut App)>;

/// One-off happenings that are not state (ARCHITECTURE.md §4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiEvent {
    /// `requestAnimationFrame(() => focus('filter-text'))`: the find row's field on
    /// capture, the filter field on Trace.
    FocusFilterText,
}

const PINNED_KEY: &str = "pinnedHosts";
const PINNED_SORT_KEY: &str = "pinnedSort";
const PINNED_ORDER_KEY: &str = "pinnedOrder";

/// `JSON.parse(stored)` as a list of strings; anything else is none.
fn stored_strings(stored: Option<String>) -> Vec<String> {
    let Some(stored) = stored else {
        return Vec::new();
    };
    match serde_json::from_str::<serde_json::Value>(&stored) {
        Ok(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| match item {
                serde_json::Value::String(host) => Some(host),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `loadPinned`: the hosts in the order they were pinned, each once.
fn load_pinned(cx: &App) -> Vec<String> {
    let mut seen = HashSet::new();
    stored_strings(read_stored(cx, PINNED_KEY))
        .into_iter()
        .filter(|host| seen.insert(host.clone()))
        .collect()
}

fn load_pinned_order(cx: &App) -> Vec<String> {
    stored_strings(read_stored(cx, PINNED_ORDER_KEY))
}

fn load_pinned_sort(cx: &App) -> PinnedSort {
    read_stored(cx, PINNED_SORT_KEY)
        .and_then(|saved| PinnedSort::from_id(&saved))
        .unwrap_or(PinnedSort::Name)
}

fn to_json(hosts: &[String]) -> String {
    serde_json::to_string(hosts).unwrap_or_else(|_| "[]".into())
}

pub struct Ui {
    /// What is painted now.
    pub view: View,
    pub trace_filter: TraceFilter,
    pub filter: FilterState,
    /// Whether the find row is open. While closed its text filter does not apply; the
    /// text is kept.
    pub find_open: bool,
    /// The selected rows in the order they were given, and the same as a set.
    selected: Vec<u64>,
    selected_set: HashSet<u64>,
    /// Row shown in the inspector and used as the anchor for shift-selection.
    pub focused_id: Option<u64>,
    /// Keep the newest flow selected as traffic arrives.
    pub follow: bool,
    /// Kept in the order the hosts were pinned, oldest first.
    pub pinned_hosts: Vec<String>,
    pub pinned_sort: PinnedSort,
    /// The pinned hosts as last arranged by dragging; used while `pinned_sort` is Manual.
    pub pinned_order: Vec<String>,
    pub sources_visible: bool,
    pub detail_layout: DetailLayout,
    /// The detail panel was closed with its button. It stays out of the way until a row
    /// is chosen.
    pub detail_closed: bool,
    pub dialog: Option<Dialog>,
    /// Waiting for its tool's screen to take it; see `open_tool_view`.
    pub tool_request: Option<ToolRequest>,
    /// The rule selected on each tool's screen, remembered while another view is shown.
    pub tool_selection: HashMap<RuleToolView, String>,
    pub connect_focus: ConnectFocus,
    /// Whether the Scripting screen's rail shows the Store panel rather than the
    /// reference. Kept while other views are shown.
    pub store_open: bool,
    /// A key for the Store panel to select and bring into view, waiting for the panel
    /// to take it (`take_store_request`), as `tool_request` waits for its screen.
    pub store_request: Option<String>,
    /// Set by a screen while it holds unsaved edits. Anything that would leave the
    /// screen is handed to it instead of happening; the screen asks, then runs it or
    /// drops it.
    leave_guard: Option<LeaveGuard>,
    /// Whether the command bar is open.
    pub command_open: bool,
    pub toast: Option<SharedString>,
    toast_timer: Option<Task<()>>,
    /// Ids matching the full-text filter, from the engine. None when that filter is off
    /// or not answered yet.
    pub deep_matches: Option<HashSet<u64>>,
    pub deep_searching: bool,
    /// Moves whenever something the flow table filters by changes (filter, find row,
    /// deep matches), so the table recomputes its rows only then (ARCHITECTURE.md §4).
    pub filter_version: u64,
}

impl EventEmitter<UiEvent> for Ui {}

/// The text filter as it currently applies: switched off while its row is hidden
/// (`activeTextFilter`).
pub fn active_text_filter(filter: &FilterState, find_open: bool) -> TextFilter {
    let text = filter.text.clone();
    if find_open || !text.enabled {
        text
    } else {
        TextFilter {
            enabled: false,
            ..text
        }
    }
}

impl Ui {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            view: View::Capture,
            trace_filter: TraceFilter::default(),
            filter: FilterState {
                protocol: ProtocolFilter::All,
                types: Vec::new(),
                statuses: Vec::new(),
                text: TextFilter {
                    enabled: true,
                    field: TextField::Url,
                    op: TextOp::Contains,
                    text: String::new(),
                },
                scope: EMPTY_SCOPE,
            },
            find_open: false,
            selected: Vec::new(),
            selected_set: HashSet::new(),
            focused_id: None,
            follow: false,
            pinned_hosts: load_pinned(cx),
            pinned_sort: load_pinned_sort(cx),
            pinned_order: load_pinned_order(cx),
            sources_visible: true,
            detail_layout: DetailLayout::Right,
            detail_closed: false,
            dialog: None,
            tool_request: None,
            tool_selection: HashMap::new(),
            connect_focus: ConnectFocus::default(),
            store_open: false,
            store_request: None,
            leave_guard: None,
            command_open: false,
            toast: None,
            toast_timer: None,
            deep_matches: None,
            deep_searching: false,
            filter_version: 0,
        }
    }

    pub fn selected(&self) -> &[u64] {
        &self.selected
    }

    pub fn is_selected(&self, id: u64) -> bool {
        self.selected_set.contains(&id)
    }

    fn filter_changed(&mut self, cx: &mut Context<Self>) {
        self.filter_version += 1;
        cx.notify();
    }

    /// Runs what would leave the current screen, unless the screen has unsaved edits:
    /// then it decides. The guard is asked after this update, so it may answer at once.
    fn leaving(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Ui, &mut Context<Ui>) + 'static,
    ) {
        match self.leave_guard.clone() {
            Some(guard) => {
                let this = cx.entity().downgrade();
                let proceed: Proceed = Box::new(move |cx| {
                    let _ = this.update(cx, act);
                });
                cx.defer(move |cx| guard(proceed, cx));
            }
            None => act(self, cx),
        }
    }

    /// Goes to a view. Like everything that leaves a screen, it waits for unsaved edits
    /// to be settled.
    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if view != self.view {
            self.leaving(cx, move |ui, cx| {
                ui.view = view;
                cx.notify();
            });
        }
    }

    /// Opens a rule tool's screen at one of its rules, or with a new rule to edit.
    pub fn open_tool_view(
        &mut self,
        tool: RuleToolView,
        target: ToolTarget,
        cx: &mut Context<Self>,
    ) {
        self.leaving(cx, move |ui, cx| {
            ui.view = View::Rule(tool);
            ui.tool_request = Some(ToolRequest {
                tool,
                rule_id: target.rule_id,
                draft: target.draft,
                pair: target.pair,
            });
            cx.notify();
        });
    }

    /// Opens Connect, scrolled to one of its parts when given.
    pub fn open_connect(&mut self, part: Option<ConnectPart>, cx: &mut Context<Self>) {
        self.leaving(cx, move |ui, cx| {
            ui.view = View::Connect;
            ui.connect_focus = ConnectFocus {
                part,
                seq: ui.connect_focus.seq + 1,
            };
            cx.notify();
        });
    }

    /// Opens Scripting with the Store panel shown, at one of its keys when given.
    /// On Scripting already, nothing is left: a script's unsaved edits stay as they are.
    pub fn open_store(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        let act = move |ui: &mut Ui, cx: &mut Context<Ui>| {
            ui.view = View::Rule(RuleToolView::Script);
            ui.store_open = true;
            ui.store_request = key;
            cx.notify();
        };
        if self.view == View::Rule(RuleToolView::Script) {
            act(self, cx);
        } else {
            self.leaving(cx, act);
        }
    }

    /// Called by the Store panel once it has shown the key asked for.
    pub fn take_store_request(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let request = self.store_request.take();
        if request.is_some() {
            cx.notify();
        }
        request
    }

    /// The rail toggle of Scripting: the Store panel, or the reference.
    pub fn set_store_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.store_open != open {
            self.store_open = open;
            cx.notify();
        }
    }

    /// Called by the screen once it has acted on `tool_request`.
    pub fn take_tool_request(&mut self, cx: &mut Context<Self>) -> Option<ToolRequest> {
        let request = self.tool_request.take();
        if request.is_some() {
            cx.notify();
        }
        request
    }

    pub fn select_rule(
        &mut self,
        tool: RuleToolView,
        rule_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.tool_selection.get(&tool) != rule_id.as_ref() {
            match rule_id {
                Some(id) => self.tool_selection.insert(tool, id),
                None => self.tool_selection.remove(&tool),
            };
            cx.notify();
        }
    }

    pub fn set_leave_guard(&mut self, guard: Option<LeaveGuard>, cx: &mut Context<Self>) {
        self.leave_guard = guard;
        cx.notify();
    }

    pub fn has_leave_guard(&self) -> bool {
        self.leave_guard.is_some()
    }

    pub fn set_trace_filter(
        &mut self,
        patch: impl FnOnce(&mut TraceFilter),
        cx: &mut Context<Self>,
    ) {
        patch(&mut self.trace_filter);
        cx.notify();
    }

    pub fn set_protocol(&mut self, protocol: ProtocolFilter, cx: &mut Context<Self>) {
        self.filter.protocol = protocol;
        if protocol == ProtocolFilter::All {
            self.filter.types.clear();
            self.filter.statuses.clear();
        }
        self.filter_changed(cx);
    }

    pub fn toggle_type(&mut self, kind: TypeFilter, cx: &mut Context<Self>) {
        toggle(&mut self.filter.types, kind);
        self.filter_changed(cx);
    }

    pub fn toggle_status(&mut self, status: StatusFilter, cx: &mut Context<Self>) {
        toggle(&mut self.filter.statuses, status);
        self.filter_changed(cx);
    }

    pub fn set_text_filter(&mut self, patch: impl FnOnce(&mut TextFilter), cx: &mut Context<Self>) {
        patch(&mut self.filter.text);
        self.filter_changed(cx);
    }

    pub fn set_find_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.find_open = open;
        self.filter_changed(cx);
    }

    /// Closes the find row and drops the protocol, type and status filters with it.
    pub fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find_open = false;
        self.filter.protocol = ProtocolFilter::All;
        self.filter.types.clear();
        self.filter.statuses.clear();
        self.filter_changed(cx);
    }

    /// A scope narrows the flow table, so choosing one goes there.
    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.leaving(cx, move |ui, cx| {
            ui.view = View::Capture;
            ui.filter.scope = scope;
            ui.filter_changed(cx);
        });
    }

    /// Chosen by hand, a row brings a closed detail panel back; following the newest
    /// flow does not.
    pub fn select(
        &mut self,
        ids: impl IntoIterator<Item = u64>,
        focused_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        // While following, every new flow is selected: that must not reopen a panel the
        // user closed.
        let reopen = focused_id.is_some() && !self.follow;
        self.selected_set.clear();
        self.selected = ids
            .into_iter()
            .filter(|id| self.selected_set.insert(*id))
            .collect();
        self.focused_id = focused_id;
        if reopen {
            self.detail_closed = false;
        }
        cx.notify();
    }

    pub fn set_follow(&mut self, follow: bool, cx: &mut Context<Self>) {
        self.follow = follow;
        cx.notify();
    }

    /// Shows one flow in capture: every scope and filter that could hide it is dropped.
    pub fn open_flow(&mut self, id: u64, cx: &mut Context<Self>) {
        self.leaving(cx, move |ui, cx| {
            ui.view = View::Capture;
            ui.follow = false;
            ui.find_open = false;
            ui.filter.protocol = ProtocolFilter::All;
            ui.filter.types.clear();
            ui.filter.statuses.clear();
            ui.filter.scope = EMPTY_SCOPE;
            ui.selected = vec![id];
            ui.selected_set = HashSet::from([id]);
            ui.focused_id = Some(id);
            ui.detail_closed = false;
            ui.filter_changed(cx);
        });
    }

    pub fn toggle_pinned(&mut self, host: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.pinned_hosts.iter().position(|h| h == host) {
            self.pinned_hosts.remove(at);
            // Pinned again later, the host goes to the end instead of back to its old
            // place.
            self.pinned_order.retain(|other| other != host);
            write_stored(cx, PINNED_ORDER_KEY, &to_json(&self.pinned_order));
        } else {
            self.pinned_hosts.push(host.to_string());
        }
        write_stored(cx, PINNED_KEY, &to_json(&self.pinned_hosts));
        self.filter_changed(cx);
    }

    pub fn set_pinned_sort(&mut self, sort: PinnedSort, cx: &mut Context<Self>) {
        write_stored(cx, PINNED_SORT_KEY, sort.id());
        self.pinned_sort = sort;
        cx.notify();
    }

    /// Takes an order arranged by dragging and switches the sort to it.
    pub fn arrange_pinned(&mut self, order: Vec<String>, cx: &mut Context<Self>) {
        write_stored(cx, PINNED_ORDER_KEY, &to_json(&order));
        write_stored(cx, PINNED_SORT_KEY, PinnedSort::Manual.id());
        self.pinned_order = order;
        self.pinned_sort = PinnedSort::Manual;
        cx.notify();
    }

    pub fn toggle_sources(&mut self, cx: &mut Context<Self>) {
        self.sources_visible = !self.sources_visible;
        cx.notify();
    }

    pub fn set_detail_layout(&mut self, layout: DetailLayout, cx: &mut Context<Self>) {
        self.detail_layout = layout;
        cx.notify();
    }

    /// Puts the detail panel away until a row is chosen again.
    pub fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail_closed = true;
        cx.notify();
    }

    pub fn open_dialog(&mut self, dialog: Option<Dialog>, cx: &mut Context<Self>) {
        self.dialog = dialog;
        cx.notify();
    }

    pub fn set_command_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.command_open = open;
        cx.notify();
    }

    pub fn set_deep_search(
        &mut self,
        matches: Option<HashSet<u64>>,
        searching: bool,
        cx: &mut Context<Self>,
    ) {
        self.deep_matches = matches;
        self.deep_searching = searching;
        self.filter_changed(cx);
    }

    /// Shows the message for `TOAST_MS`. A new one replaces the one on screen and starts
    /// the time again.
    pub fn show_toast(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast = Some(message.into());
        // Dropping the old timer cancels it.
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(TOAST_MS))
                .await;
            let _ = this.update(cx, |ui, cx| {
                ui.toast = None;
                ui.toast_timer = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Asks for the focus to go to the filter field once it is on screen.
    pub fn focus_filter_text(&mut self, cx: &mut Context<Self>) {
        cx.emit(UiEvent::FocusFilterText);
    }
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, item: T) {
    match list.iter().position(|other| *other == item) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(item),
    }
}

/// ui.ts `setTheme`: paints the choice and remembers it.
pub fn set_theme(choice: ThemeChoice, cx: &mut App) {
    theme::apply(choice, cx);
    if cx.has_global::<crate::prefs::Prefs>() {
        cx.update_global::<crate::prefs::Prefs, _>(|prefs, _| {
            choice::save_theme_choice(prefs, choice)
        });
    }
}

/// ui.ts `toggleTheme`: plain dark or light, the other base from what is painted.
pub fn toggle_theme(cx: &mut App) {
    let painted = cx.global::<AppTheme>().id;
    set_theme(
        ThemeChoice::Theme(match painted.base() {
            ThemeBase::Dark => ThemeId::Light,
            ThemeBase::Light => ThemeId::Dark,
        }),
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};

    #[test]
    fn stored_lists_read_as_json_parse_does() {
        assert_eq!(
            stored_strings(Some(r#"["a.test", 3, "b.test"]"#.into())),
            ["a.test", "b.test"]
        );
        assert!(stored_strings(Some("{not json".into())).is_empty());
        assert!(stored_strings(Some(r#"{"a": 1}"#.into())).is_empty());
        assert!(stored_strings(None).is_empty());
        assert_eq!(to_json(&["a.test".into()]), r#"["a.test"]"#);
    }

    #[test]
    fn the_text_filter_applies_only_while_the_find_row_is_open() {
        let filter = FilterState {
            protocol: ProtocolFilter::All,
            types: vec![],
            statuses: vec![],
            text: TextFilter {
                enabled: true,
                field: TextField::Url,
                op: TextOp::Contains,
                text: "x".into(),
            },
            scope: EMPTY_SCOPE,
        };
        assert!(active_text_filter(&filter, true).enabled);
        assert!(!active_text_filter(&filter, false).enabled);
        assert_eq!(active_text_filter(&filter, false).text, "x");
    }

    #[gpui::test]
    fn a_new_toast_replaces_the_old_and_starts_the_time_again(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        ui.update(cx, |ui, cx| ui.show_toast("one", cx));
        cx.executor()
            .advance_clock(Duration::from_millis(TOAST_MS - 100));
        ui.update(cx, |ui, cx| ui.show_toast("two", cx));
        cx.executor().advance_clock(Duration::from_millis(200));
        assert_eq!(
            ui.read_with(cx, |ui, _| ui.toast.clone()),
            Some("two".into())
        );
        cx.executor().advance_clock(Duration::from_millis(TOAST_MS));
        assert_eq!(ui.read_with(cx, |ui, _| ui.toast.clone()), None);
    }

    #[gpui::test]
    fn choosing_a_row_by_hand_reopens_the_closed_inspector(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        ui.update(cx, |ui, cx| {
            ui.close_detail(cx);
            ui.set_follow(true, cx);
            ui.select([4], Some(4), cx);
            assert!(ui.detail_closed);
            ui.set_follow(false, cx);
            ui.select([4, 5, 4], Some(5), cx);
            assert!(!ui.detail_closed);
            assert_eq!(ui.selected(), [4, 5]);
            assert!(ui.is_selected(5));
        });
    }

    #[gpui::test]
    fn a_leave_guard_holds_the_view_until_it_proceeds(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let held: Rc<std::cell::RefCell<Option<Proceed>>> = Rc::default();
        let keep = held.clone();
        ui.update(cx, |ui, cx| {
            ui.set_view(View::Diff, cx);
            assert_eq!(ui.view, View::Diff);
            ui.set_leave_guard(
                Some(Rc::new(move |proceed, _| {
                    *keep.borrow_mut() = Some(proceed);
                })),
                cx,
            );
            ui.set_view(View::Capture, cx);
        });
        cx.run_until_parked();
        assert_eq!(ui.read_with(cx, |ui, _| ui.view), View::Diff);
        let proceed = held.borrow_mut().take().expect("asked");
        cx.update(proceed);
        assert_eq!(ui.read_with(cx, |ui, _| ui.view), View::Capture);
    }

    #[gpui::test]
    fn closing_find_drops_the_row_filters_but_keeps_the_text(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        ui.update(cx, |ui, cx| {
            ui.set_protocol(ProtocolFilter::Http, cx);
            ui.toggle_type(TypeFilter::Json, cx);
            ui.toggle_status(StatusFilter::S4xx, cx);
            ui.set_text_filter(|text| text.text = "cart".into(), cx);
            ui.set_find_open(true, cx);
            ui.close_find(cx);
            assert!(!ui.find_open);
            assert_eq!(ui.filter.protocol, ProtocolFilter::All);
            assert!(ui.filter.types.is_empty() && ui.filter.statuses.is_empty());
            assert_eq!(ui.filter.text.text, "cart");
        });
    }
}
