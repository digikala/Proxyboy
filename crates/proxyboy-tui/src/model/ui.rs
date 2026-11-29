//! `Ui`: ported from `crates/proxyboy-app/src/model/ui.rs` (ui.ts). What is on screen:
//! the view, selection, filters, layout, the dialog and the toast. The theme is not
//! here: `Model` keeps the choice and `theme/` paints it.
//!
//! A screen's request (`tool_request`, `connect_focus`) is kept as state, as in ui.ts, so
//! a screen that is built after the request still finds it; the screen takes it.
//!
//! What gpui did with closures and timers is data here: the toast carries the tick it
//! ends at, and the leave guard is a flag plus the one `Leave` parked behind it (the
//! screen with unsaved edits shows Save, Discard, Stay and calls `settle_leave`).

use std::collections::{HashMap, HashSet};

use crate::prefs::Prefs;
use proxyboy_core::rules::{MockRule, RedirectRule, ScriptRule};
use proxyboy_core::TraceLevel;
use proxyboy_logic::filters::{
    FilterState, ProtocolFilter, Scope, StatusFilter, TextField, TextFilter, TextOp, TypeFilter,
    EMPTY_SCOPE,
};
use proxyboy_logic::pins::PinnedSort;

use super::TICK_MS;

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

/// What fills the screen between the top bar and the status bar: capture (the home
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
/// is not needed: the request is an event the screen takes.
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
/// The same in ticks of the loop.
pub const TOAST_TICKS: u64 = TOAST_MS / TICK_MS;

/// The message at the bottom of the screen and the tick it goes away at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub until_tick: u64,
}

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

/// What would leave the current screen: parked while a screen holds unsaved edits
/// (ui.ts `leaveGuard`), run by `settle_leave` once they are settled. The app passed a
/// closure (`Proceed`); these are the five things the closures did.
#[derive(Clone, Debug)]
pub enum Leave {
    View(View),
    Tool {
        tool: RuleToolView,
        target: ToolTarget,
    },
    Connect(Option<ConnectPart>),
    Scope(Scope),
    Flow(u64),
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
fn load_pinned(prefs: &Prefs) -> Vec<String> {
    let mut seen = HashSet::new();
    stored_strings(prefs.read(PINNED_KEY))
        .into_iter()
        .filter(|host| seen.insert(host.clone()))
        .collect()
}

fn load_pinned_order(prefs: &Prefs) -> Vec<String> {
    stored_strings(prefs.read(PINNED_ORDER_KEY))
}

fn load_pinned_sort(prefs: &Prefs) -> PinnedSort {
    prefs
        .read(PINNED_SORT_KEY)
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
    /// Set by a screen while it holds unsaved edits. Anything that would leave the
    /// screen is parked in `pending_leave` instead of happening; the screen asks, then
    /// `settle_leave` runs it or drops it.
    leave_guard: bool,
    pending_leave: Option<Leave>,
    /// Whether the command bar is open.
    pub command_open: bool,
    pub toast: Option<Toast>,
    /// Ids matching the full-text filter, from the engine. None when that filter is off
    /// or not answered yet.
    pub deep_matches: Option<HashSet<u64>>,
    pub deep_searching: bool,
    /// Moves whenever something the flow table filters by changes (filter, find row,
    /// deep matches), so the table recomputes its rows only then.
    pub filter_version: u64,
}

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
    pub fn new(prefs: &Prefs) -> Self {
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
            pinned_hosts: load_pinned(prefs),
            pinned_sort: load_pinned_sort(prefs),
            pinned_order: load_pinned_order(prefs),
            sources_visible: true,
            detail_layout: DetailLayout::Right,
            detail_closed: false,
            dialog: None,
            tool_request: None,
            tool_selection: HashMap::new(),
            connect_focus: ConnectFocus::default(),
            leave_guard: false,
            pending_leave: None,
            command_open: false,
            toast: None,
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

    fn filter_changed(&mut self) -> bool {
        self.filter_version += 1;
        true
    }

    /// Runs what would leave the current screen, unless the screen has unsaved edits:
    /// then it is parked and the screen decides (`settle_leave`).
    fn leaving(&mut self, leave: Leave) -> bool {
        if self.leave_guard {
            self.pending_leave = Some(leave);
            true
        } else {
            self.apply_leave(leave)
        }
    }

    fn apply_leave(&mut self, leave: Leave) -> bool {
        match leave {
            Leave::View(view) => {
                self.view = view;
            }
            Leave::Tool { tool, target } => {
                self.view = View::Rule(tool);
                self.tool_request = Some(ToolRequest {
                    tool,
                    rule_id: target.rule_id,
                    draft: target.draft,
                    pair: target.pair,
                });
            }
            Leave::Connect(part) => {
                self.view = View::Connect;
                self.connect_focus = ConnectFocus {
                    part,
                    seq: self.connect_focus.seq + 1,
                };
            }
            Leave::Scope(scope) => {
                self.view = View::Capture;
                self.filter.scope = scope;
                return self.filter_changed();
            }
            Leave::Flow(id) => {
                self.view = View::Capture;
                self.follow = false;
                self.find_open = false;
                self.filter.protocol = ProtocolFilter::All;
                self.filter.types.clear();
                self.filter.statuses.clear();
                self.filter.scope = EMPTY_SCOPE;
                self.selected = vec![id];
                self.selected_set = HashSet::from([id]);
                self.focused_id = Some(id);
                self.detail_closed = false;
                return self.filter_changed();
            }
        }
        true
    }

    /// Goes to a view. Like everything that leaves a screen, it waits for unsaved edits
    /// to be settled.
    #[must_use]
    pub fn set_view(&mut self, view: View) -> bool {
        if view == self.view {
            return false;
        }
        self.leaving(Leave::View(view))
    }

    /// Opens a rule tool's screen at one of its rules, or with a new rule to edit.
    #[must_use]
    pub fn open_tool_view(&mut self, tool: RuleToolView, target: ToolTarget) -> bool {
        self.leaving(Leave::Tool { tool, target })
    }

    /// Opens Connect, scrolled to one of its parts when given.
    #[must_use]
    pub fn open_connect(&mut self, part: Option<ConnectPart>) -> bool {
        self.leaving(Leave::Connect(part))
    }

    /// Called by the screen once it has acted on `tool_request`. Something taken means
    /// the screen changed: draw again.
    pub fn take_tool_request(&mut self) -> Option<ToolRequest> {
        self.tool_request.take()
    }

    #[must_use]
    pub fn select_rule(&mut self, tool: RuleToolView, rule_id: Option<String>) -> bool {
        if self.tool_selection.get(&tool) == rule_id.as_ref() {
            return false;
        }
        match rule_id {
            Some(id) => self.tool_selection.insert(tool, id),
            None => self.tool_selection.remove(&tool),
        };
        true
    }

    /// Held by a screen exactly while it has unsaved edits (`useLeaveGuard`). Dropping
    /// the guard drops what was parked behind it too.
    #[must_use]
    pub fn set_leave_guard(&mut self, guard: bool) -> bool {
        self.leave_guard = guard;
        if !guard {
            self.pending_leave = None;
        }
        true
    }

    pub fn has_leave_guard(&self) -> bool {
        self.leave_guard
    }

    /// Something waits for the unsaved edits: the screen shows Save, Discard, Stay.
    pub fn pending_leave(&self) -> Option<&Leave> {
        self.pending_leave.as_ref()
    }

    /// `settle`: once the edits are saved or dropped, `true` lets what waits go on;
    /// `false` stays and forgets it.
    #[must_use]
    pub fn settle_leave(&mut self, leave: bool) -> bool {
        let Some(parked) = self.pending_leave.take() else {
            return false;
        };
        if leave {
            let _ = self.apply_leave(parked);
        }
        true
    }

    #[must_use]
    pub fn set_trace_filter(&mut self, patch: impl FnOnce(&mut TraceFilter)) -> bool {
        patch(&mut self.trace_filter);
        true
    }

    #[must_use]
    pub fn set_protocol(&mut self, protocol: ProtocolFilter) -> bool {
        self.filter.protocol = protocol;
        if protocol == ProtocolFilter::All {
            self.filter.types.clear();
            self.filter.statuses.clear();
        }
        self.filter_changed()
    }

    #[must_use]
    pub fn toggle_type(&mut self, kind: TypeFilter) -> bool {
        toggle(&mut self.filter.types, kind);
        self.filter_changed()
    }

    #[must_use]
    pub fn toggle_status(&mut self, status: StatusFilter) -> bool {
        toggle(&mut self.filter.statuses, status);
        self.filter_changed()
    }

    #[must_use]
    pub fn set_text_filter(&mut self, patch: impl FnOnce(&mut TextFilter)) -> bool {
        patch(&mut self.filter.text);
        self.filter_changed()
    }

    #[must_use]
    pub fn set_find_open(&mut self, open: bool) -> bool {
        self.find_open = open;
        self.filter_changed()
    }

    /// Closes the find row and drops the protocol, type and status filters with it.
    #[must_use]
    pub fn close_find(&mut self) -> bool {
        self.find_open = false;
        self.filter.protocol = ProtocolFilter::All;
        self.filter.types.clear();
        self.filter.statuses.clear();
        self.filter_changed()
    }

    /// A scope narrows the flow table, so choosing one goes there.
    #[must_use]
    pub fn set_scope(&mut self, scope: Scope) -> bool {
        self.leaving(Leave::Scope(scope))
    }

    /// Chosen by hand, a row brings a closed detail panel back; following the newest
    /// flow does not.
    #[must_use]
    pub fn select(&mut self, ids: impl IntoIterator<Item = u64>, focused_id: Option<u64>) -> bool {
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
        true
    }

    #[must_use]
    pub fn set_follow(&mut self, follow: bool) -> bool {
        self.follow = follow;
        true
    }

    /// Shows one flow in capture: every scope and filter that could hide it is dropped.
    #[must_use]
    pub fn open_flow(&mut self, id: u64) -> bool {
        self.leaving(Leave::Flow(id))
    }

    #[must_use]
    pub fn toggle_pinned(&mut self, host: &str, prefs: &mut Prefs) -> bool {
        if let Some(at) = self.pinned_hosts.iter().position(|h| h == host) {
            self.pinned_hosts.remove(at);
            // Pinned again later, the host goes to the end instead of back to its old
            // place.
            self.pinned_order.retain(|other| other != host);
            prefs.write(PINNED_ORDER_KEY, &to_json(&self.pinned_order));
        } else {
            self.pinned_hosts.push(host.to_string());
        }
        prefs.write(PINNED_KEY, &to_json(&self.pinned_hosts));
        self.filter_changed()
    }

    #[must_use]
    pub fn set_pinned_sort(&mut self, sort: PinnedSort, prefs: &mut Prefs) -> bool {
        prefs.write(PINNED_SORT_KEY, sort.id());
        self.pinned_sort = sort;
        true
    }

    /// Takes an order arranged by hand and switches the sort to it.
    #[must_use]
    pub fn arrange_pinned(&mut self, order: Vec<String>, prefs: &mut Prefs) -> bool {
        prefs.write(PINNED_ORDER_KEY, &to_json(&order));
        prefs.write(PINNED_SORT_KEY, PinnedSort::Manual.id());
        self.pinned_order = order;
        self.pinned_sort = PinnedSort::Manual;
        true
    }

    #[must_use]
    pub fn toggle_sources(&mut self) -> bool {
        self.sources_visible = !self.sources_visible;
        true
    }

    #[must_use]
    pub fn set_detail_layout(&mut self, layout: DetailLayout) -> bool {
        self.detail_layout = layout;
        true
    }

    /// Puts the detail panel away until a row is chosen again.
    #[must_use]
    pub fn close_detail(&mut self) -> bool {
        self.detail_closed = true;
        true
    }

    #[must_use]
    pub fn open_dialog(&mut self, dialog: Option<Dialog>) -> bool {
        self.dialog = dialog;
        true
    }

    #[must_use]
    pub fn set_command_open(&mut self, open: bool) -> bool {
        self.command_open = open;
        true
    }

    #[must_use]
    pub fn set_deep_search(&mut self, matches: Option<HashSet<u64>>, searching: bool) -> bool {
        self.deep_matches = matches;
        self.deep_searching = searching;
        self.filter_changed()
    }

    /// Shows the message for `TOAST_MS` from `now`. A new one replaces the one on screen
    /// and starts the time again.
    #[must_use]
    pub fn show_toast(&mut self, message: impl Into<String>, now: u64) -> bool {
        self.toast = Some(Toast {
            text: message.into(),
            until_tick: now + TOAST_TICKS,
        });
        true
    }

    /// The toast's timer, run on the tick: true when the toast just went away.
    #[must_use]
    pub fn expire_toast(&mut self, now: u64) -> bool {
        if self
            .toast
            .as_ref()
            .is_some_and(|toast| toast.until_tick <= now)
        {
            self.toast = None;
            return true;
        }
        false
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ui() -> Ui {
        Ui::new(&Prefs::unavailable())
    }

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

    #[test]
    fn a_new_toast_replaces_the_old_and_starts_the_time_again() {
        let mut ui = ui();
        assert!(ui.show_toast("one", 0));
        let later = TOAST_TICKS - 1;
        assert!(!ui.expire_toast(later));
        assert!(ui.show_toast("two", later));
        assert!(!ui.expire_toast(later + 2));
        assert_eq!(ui.toast.as_ref().map(|t| t.text.as_str()), Some("two"));
        assert!(ui.expire_toast(later + TOAST_TICKS));
        assert_eq!(ui.toast, None);
        assert!(!ui.expire_toast(later + TOAST_TICKS + 1));
    }

    #[test]
    fn choosing_a_row_by_hand_reopens_the_closed_inspector() {
        let mut ui = ui();
        assert!(ui.close_detail());
        assert!(ui.set_follow(true));
        assert!(ui.select([4], Some(4)));
        assert!(ui.detail_closed);
        assert!(ui.set_follow(false));
        assert!(ui.select([4, 5, 4], Some(5)));
        assert!(!ui.detail_closed);
        assert_eq!(ui.selected(), [4, 5]);
        assert!(ui.is_selected(5));
    }

    #[test]
    fn a_leave_guard_holds_the_view_until_it_proceeds() {
        let mut ui = ui();
        assert!(ui.set_view(View::Diff));
        assert_eq!(ui.view, View::Diff);
        assert!(!ui.set_view(View::Diff));
        assert!(ui.set_leave_guard(true));
        assert!(ui.set_view(View::Capture));
        assert_eq!(ui.view, View::Diff);
        assert!(matches!(
            ui.pending_leave(),
            Some(Leave::View(View::Capture))
        ));
        assert!(ui.settle_leave(true));
        assert_eq!(ui.view, View::Capture);
        assert!(!ui.settle_leave(true));

        // Staying forgets what was parked; so does dropping the guard.
        assert!(ui.set_view(View::Trace));
        assert!(ui.pending_leave().is_some());
        assert!(ui.settle_leave(false));
        assert_eq!(ui.view, View::Capture);
        assert!(ui.set_view(View::Trace));
        assert!(ui.set_leave_guard(false));
        assert!(ui.pending_leave().is_none());
        assert_eq!(ui.view, View::Capture);
    }

    #[test]
    fn closing_find_drops_the_row_filters_but_keeps_the_text() {
        let mut ui = ui();
        assert!(ui.set_protocol(ProtocolFilter::Http));
        assert!(ui.toggle_type(TypeFilter::Json));
        assert!(ui.toggle_status(StatusFilter::S4xx));
        assert!(ui.set_text_filter(|text| text.text = "cart".into()));
        assert!(ui.set_find_open(true));
        assert!(ui.close_find());
        assert!(!ui.find_open);
        assert_eq!(ui.filter.protocol, ProtocolFilter::All);
        assert!(ui.filter.types.is_empty() && ui.filter.statuses.is_empty());
        assert_eq!(ui.filter.text.text, "cart");
    }

    #[test]
    fn opening_a_flow_drops_every_filter_and_selects_it() {
        let mut ui = ui();
        assert!(ui.set_view(View::Trace));
        assert!(ui.set_follow(true));
        assert!(ui.set_scope(Scope {
            host: Some("a.test".into()),
            ..Scope::default()
        }));
        assert_eq!(ui.view, View::Capture);
        assert!(ui.set_find_open(true));
        assert!(ui.close_detail());
        assert!(ui.open_flow(7));
        assert!(!ui.follow && !ui.find_open && !ui.detail_closed);
        assert_eq!(ui.filter.scope, EMPTY_SCOPE);
        assert_eq!(ui.selected(), [7]);
        assert_eq!(ui.focused_id, Some(7));
    }

    #[test]
    fn a_tool_request_waits_for_its_screen() {
        let mut ui = ui();
        assert!(ui.open_tool_view(
            RuleToolView::Expose,
            ToolTarget {
                pair: Some(PairRequest { port: Some(3000) }),
                ..ToolTarget::default()
            }
        ));
        assert_eq!(ui.view, View::Rule(RuleToolView::Expose));
        let request = ui.take_tool_request().expect("kept for the screen");
        assert_eq!(request.pair, Some(PairRequest { port: Some(3000) }));
        assert!(ui.take_tool_request().is_none());

        assert!(ui.open_connect(Some(ConnectPart::Settings)));
        assert_eq!(ui.view, View::Connect);
        assert_eq!(ui.connect_focus.part, Some(ConnectPart::Settings));
        assert_eq!(ui.connect_focus.seq, 1);
        assert!(ui.open_connect(Some(ConnectPart::Settings)));
        assert_eq!(ui.connect_focus.seq, 2);
    }
}
