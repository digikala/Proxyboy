//! What the Trace screen derives from the stores and what it keeps between draws.
//!
//! The derivations are `crates/proxyboy-app/src/screens/trace/rows.rs` (`useTraceRows` of
//! `src/store/derived.ts`, the tags and level chips of `TraceFilters.tsx`, the flow just
//! before a line and the sender of `TraceDetail.tsx`, the counts of `TraceScreen.tsx`),
//! with its tests. They read `Flows`, so they live beside the model rather than in
//! proxyboy-logic.
//!
//! `TraceState` is what the app's `TraceScreen`, `TraceList`, `TraceFilters` and
//! `TraceDetail` entities kept in their fields: the rows memo, the effects' dependencies
//! (follow, bring a row chosen elsewhere into view), the text field, the control the
//! keyboard is on in the filters and in the detail, the scroll of the list and of the
//! detail, and the data tree. The app keys the screen's state to Trace being shown
//! (`window.use_keyed_state`), so it starts over each time Trace opens: `refresh`
//! unmounts it on every other view.

use std::collections::HashMap;
use std::rc::Rc;

use proxyboy_core::flow::FlowTag;
use proxyboy_core::{DeviceList, FlowSummary, TraceLevel, TraceLine};
use ratatui::layout::Rect;
use serde_json::Value;

use super::flows::Flows;
use super::ui::{TraceFilter, Ui, View};
use crate::widgets::field::{field, Field};
use crate::widgets::json_tree::JsonTree;
use proxyboy_logic::json_diff::scalar_json;

/// The four levels, in the order the chips show them.
pub const LEVELS: [TraceLevel; 4] = [
    TraceLevel::Debug,
    TraceLevel::Info,
    TraceLevel::Warn,
    TraceLevel::Error,
];

/// A row of the trace: a trace line or a flow, by id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceRow {
    Line(u64),
    Request(u64),
}

impl TraceRow {
    pub fn id(self) -> u64 {
        match self {
            TraceRow::Line(id) | TraceRow::Request(id) => id,
        }
    }

    pub fn is_line(self) -> bool {
        matches!(self, TraceRow::Line(_))
    }
}

/// The ids of the trace lines in the order they arrived. The React store's `Map` keeps
/// insertion order; the lines come in id order, so sorting by id gives the same.
pub fn line_order(lines: &HashMap<u64, TraceLine>) -> Vec<u64> {
    let mut ids: Vec<u64> = lines.keys().copied().collect();
    ids.sort_unstable();
    ids
}

/// `JSON.stringify(value)`: compact, numbers as JavaScript writes them.
pub fn js_stringify(value: &Value) -> String {
    fn go(value: &Value, out: &mut String) {
        match value {
            Value::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    go(item, out);
                }
                out.push(']');
            }
            Value::Object(members) => {
                out.push('{');
                for (index, (key, item)) in members.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::to_string(key).unwrap_or_default());
                    out.push(':');
                    go(item, out);
                }
                out.push('}');
            }
            scalar => out.push_str(&scalar_json(scalar)),
        }
    }
    let mut out = String::new();
    go(value, &mut out);
    out
}

/// `line.data == null ? null : JSON.stringify(line.data)`.
pub fn line_data(line: &TraceLine) -> Option<String> {
    match &line.data {
        None | Some(Value::Null) => None,
        Some(data) => Some(js_stringify(data)),
    }
}

/// Trace lines and requests that pass the trace's filter, in the order they happened.
/// Both take their ids from one sequence, so merging by id is merging by arrival.
pub fn trace_rows(flows: &Flows, lines: &[u64], filter: &TraceFilter) -> Vec<TraceRow> {
    let needle = filter.text.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&needle);
    // Levels and tags pick trace lines; flows have neither and are kept or hidden as a
    // whole. A line without a tag is shown only while no tag is chosen.
    let shows_line = |line: &TraceLine| {
        (filter.levels.is_empty() || filter.levels.contains(&line.level))
            && (filter.tags.is_empty()
                || line
                    .tag
                    .as_ref()
                    .is_some_and(|tag| filter.tags.contains(tag)))
            && (needle.is_empty()
                || has(&line.message)
                || line.tag.as_deref().is_some_and(has)
                || has(&line.client)
                || line_data(line).is_some_and(|data| has(&data)))
    };
    let shows_flow = |flow: &FlowSummary| {
        needle.is_empty()
            || has(&flow.url)
            || has(&flow.method)
            || has(&flow.client)
            || flow.status.is_some_and(|status| has(&status.to_string()))
    };

    let mut rows = Vec::with_capacity(flows.order.len() + lines.len());
    let mut next = 0;
    let mut take_lines_before = |id: u64, rows: &mut Vec<TraceRow>| {
        while next < lines.len() && lines[next] < id {
            if flows.trace_lines.get(&lines[next]).is_some_and(shows_line) {
                rows.push(TraceRow::Line(lines[next]));
            }
            next += 1;
        }
    };
    for &id in &flows.order {
        take_lines_before(id, &mut rows);
        if let Some(flow) = flows.by_id.get(&id) {
            if filter.show_requests && shows_flow(flow) {
                rows.push(TraceRow::Request(id));
            }
        }
    }
    take_lines_before(u64::MAX, &mut rows);
    rows
}

/// Every tag the trace lines in memory carry, in the order they first appeared.
pub fn seen_tags(flows: &Flows, lines: &[u64]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for id in lines {
        if let Some(tag) = flows.trace_lines.get(id).and_then(|line| line.tag.as_ref()) {
            if !seen.contains(tag) {
                seen.push(tag.clone());
            }
        }
    }
    seen
}

/// The tags on offer: those seen, then a chosen tag whose last line is gone, so it can
/// still be switched off.
pub fn offered_tags(seen: &[String], chosen: &[String]) -> Vec<String> {
    let mut tags = seen.to_vec();
    tags.extend(chosen.iter().filter(|tag| !seen.contains(tag)).cloned());
    tags
}

/// Whether a level's chip is lit: no level chosen means every level.
pub fn level_lit(levels: &[TraceLevel], level: TraceLevel) -> bool {
    levels.is_empty() || levels.contains(&level)
}

/// A level chip switches its own level; switching off the last one lit goes back to
/// all, since a filter that shows no line at all is never what was meant.
pub fn toggle_level(levels: &[TraceLevel], level: TraceLevel) -> Vec<TraceLevel> {
    let lit: Vec<TraceLevel> = if levels.is_empty() {
        LEVELS.to_vec()
    } else {
        levels.to_vec()
    };
    let next: Vec<TraceLevel> = if lit.contains(&level) {
        lit.into_iter().filter(|l| *l != level).collect()
    } else {
        lit.into_iter().chain([level]).collect()
    };
    if next.is_empty() || next.len() == LEVELS.len() {
        Vec::new()
    } else {
        LEVELS.into_iter().filter(|l| next.contains(l)).collect()
    }
}

/// A chosen tag goes, an unchosen one is added.
pub fn toggle_tag(tags: &[String], tag: &str) -> Vec<String> {
    if tags.iter().any(|t| t == tag) {
        tags.iter().filter(|t| *t != tag).cloned().collect()
    } else {
        tags.iter().cloned().chain([tag.to_string()]).collect()
    }
}

/// The newest flow that arrived before `id`; flows and lines share one id sequence.
pub fn flow_before(flows: &Flows, id: u64) -> Option<&FlowSummary> {
    let at = flows.order.partition_point(|other| *other < id);
    at.checked_sub(1)
        .and_then(|before| flows.by_id.get(&flows.order[before]))
}

/// "from 192.168.1.44 (Pixel 8)" for a paired device, otherwise the sender and its
/// address.
pub fn sender(client: &str, client_addr: &str, devices: Option<&DeviceList>) -> String {
    let device = devices.and_then(|list| {
        list.devices
            .iter()
            .find(|device| device.ip.to_string() == client)
            .map(|device| device.name.as_str())
            .filter(|name| !name.is_empty())
    });
    if let Some(device) = device {
        return format!("from {client} ({device})");
    }
    if !client_addr.is_empty() && client_addr != client {
        format!("from {client} ({client_addr})")
    } else {
        format!("from {client}")
    }
}

/// `TOOL_OF_TAG`: the verb shown for what the engine records on a flow.
pub fn tool_name(tag: FlowTag) -> &'static str {
    match tag {
        FlowTag::Mock => "mock",
        FlowTag::Redirect => "redirect",
        FlowTag::Script => "script",
        FlowTag::Expose => "expose",
    }
}

/// `n.toLocaleString('en-US')`.
pub fn en_us(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", en_us(n), if n == 1 { one } else { many })
}

/// What the status bar says under the trace.
pub fn status_counts(shown: usize, total: usize, selected: usize) -> String {
    let selected = if selected > 1 {
        format!("{selected} selected · ")
    } else {
        String::new()
    };
    let lines = plural(total, "trace line", "trace lines");
    let counts = if shown == total {
        lines
    } else {
        format!("{} of {lines}", en_us(shown))
    };
    format!("{selected}{counts} · the newest 10,000 are kept · clear removes them with the flows")
}

// ------------------------------------------------------------------------- the state

/// The controls of the heading and the filters, in the app's Tab order: the Show choice,
/// the level chips, `all` and the tags, the text field and its clear button.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FilterStop {
    Show,
    Level(TraceLevel),
    TagAll,
    Tag(String),
    #[default]
    Text,
    /// "Clear the text filter", while there is text.
    Clear,
}

/// The controls of the column beside the list, in the app's Tab order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetailStop {
    /// "Close the details".
    #[default]
    Close,
    /// The line's data as a tree.
    Tree,
    CopyMessage,
    CopyJson,
    /// The link to the flow just before the line.
    JustBefore,
    /// A flow's "Open in capture".
    OpenInCapture,
    /// "Settings", while trace lines are dropped.
    Settings,
    /// "Copy the snippet".
    CopySnippet,
}

/// What a press on the screen lands on, recorded while drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraceHit {
    /// One of the Show choice's segments, by index.
    Show(usize),
    Filter(FilterStop),
    Row(u64),
    Detail(DetailStop),
}

/// What an item of a trace row's menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraceCommand {
    /// Copies the text; the toast says `{what} copied`.
    Copy {
        text: String,
        what: &'static str,
    },
    OpenFlow(u64),
    Delete(Vec<u64>),
}

/// Where the list has to scroll once its height is known (at the next draw).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    End,
    Row(usize),
}

/// The effects' dependencies (`[lastId, follow]`), compared with what they last ran for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FollowDeps {
    last_id: Option<u64>,
    follow: bool,
}

#[derive(Debug)]
pub struct TraceState {
    mounted: bool,
    /// The lines in arrival order, and the `trace_version` they were sorted for.
    lines: Vec<u64>,
    lines_version: Option<u64>,
    /// `useTraceRows`, and what it was computed for.
    rows: Rc<Vec<TraceRow>>,
    rows_key: Option<(u64, u64, TraceFilter)>,
    /// How many of the rows are trace lines, for the status bar.
    shown_lines: usize,
    /// `useSeenTags`, and the `trace_version` it was computed for.
    seen: Vec<String>,
    seen_version: Option<u64>,
    follow_deps: Option<FollowDeps>,
    seen_focus: Option<Option<u64>>,
    /// The first row drawn and the rows the list shows, from the last draw.
    pub offset: usize,
    pub height: usize,
    pub reveal: Option<Reveal>,
    /// The last plain press on a row and its tick, for a double click.
    pub last_press: Option<(u64, u64)>,
    pub filter_stop: FilterStop,
    /// The text filter (`placeholder("find")`), showing `Ui.trace_filter.text`.
    pub text: Field,
    pub detail_stop: DetailStop,
    /// The detail column's scroll, in rows, and the rows it shows.
    pub detail_offset: usize,
    pub detail_height: usize,
    /// Where the data tree's first row sits in the column's content, from the last draw.
    pub tree_top: Option<usize>,
    /// The first and last rows of the column's content each control takes, from the
    /// last draw.
    pub stop_rows: Vec<(DetailStop, usize, usize)>,
    /// The focused row the column was last scrolled for.
    detail_for: Option<u64>,
    /// The focused row and `trace_version` the tree was last given text for.
    tree_for: Option<(Option<u64>, u64)>,
    pub tree: JsonTree,
    /// The controls drawn, for the mouse.
    pub hits: Vec<(Rect, TraceHit)>,
    /// Where the list and the detail column were drawn.
    pub list_area: Rect,
    pub detail_area: Rect,
}

impl Default for TraceState {
    fn default() -> Self {
        Self {
            mounted: false,
            lines: Vec::new(),
            lines_version: None,
            rows: Rc::default(),
            rows_key: None,
            shown_lines: 0,
            seen: Vec::new(),
            seen_version: None,
            follow_deps: None,
            seen_focus: None,
            offset: 0,
            height: 0,
            reveal: None,
            last_press: None,
            filter_stop: FilterStop::Text,
            text: field("").placeholder("find"),
            detail_stop: DetailStop::Close,
            detail_offset: 0,
            detail_height: 0,
            tree_top: None,
            stop_rows: Vec::new(),
            detail_for: None,
            tree_for: None,
            tree: JsonTree::default(),
            hits: Vec::new(),
            list_area: Rect::default(),
            detail_area: Rect::default(),
        }
    }
}

impl TraceState {
    pub fn rows(&self) -> &Rc<Vec<TraceRow>> {
        &self.rows
    }

    /// How many trace lines pass the filter (the status bar's "shown").
    pub fn shown_lines(&self) -> usize {
        self.shown_lines
    }

    /// The tags the chips offer: those seen, then a chosen one whose lines are gone.
    pub fn seen(&self) -> &[String] {
        &self.seen
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|row| row.id() == id)
    }

    /// Parked at the bottom: less than two rows below the view.
    fn at_bottom(&self) -> bool {
        self.rows.len().saturating_sub(self.offset + self.height) < 2
    }

    /// The largest offset that still fills the view.
    pub fn max_offset(&self) -> usize {
        self.rows.len().saturating_sub(self.height)
    }

    pub fn scroll_by(&mut self, by: isize) {
        self.offset = self.offset.saturating_add_signed(by).min(self.max_offset());
    }

    fn unmount(&mut self) {
        if self.mounted {
            *self = TraceState::default();
        }
    }

    /// Brings the rows up to date and runs the effects of the TSX: follow what arrives,
    /// bring a row selected from elsewhere into view, show the focused line's data as a
    /// tree, and show the store's text in the field. True when the screen changed.
    pub fn refresh(&mut self, flows: &Flows, ui: &mut Ui) -> bool {
        if ui.view != View::Trace {
            self.unmount();
            return false;
        }
        let mut dirty = false;
        let remount = !self.mounted;
        self.mounted = true;
        // `atBottom` is measured as the list was before the new rows; a new list starts
        // there.
        let at_bottom = remount || self.at_bottom();

        if self.lines_version != Some(flows.trace_version) {
            self.lines_version = Some(flows.trace_version);
            self.lines = line_order(&flows.trace_lines);
        }
        if self.seen_version != Some(flows.trace_version) {
            self.seen_version = Some(flows.trace_version);
            self.seen = seen_tags(flows, &self.lines);
        }
        let key = (flows.version, flows.trace_version, ui.trace_filter.clone());
        if self.rows_key.as_ref() != Some(&key) {
            let rows = trace_rows(flows, &self.lines, &key.2);
            self.shown_lines = rows.iter().filter(|row| row.is_line()).count();
            self.rows = Rc::new(rows);
            self.rows_key = Some(key);
            dirty = true;
        }

        // Follow what arrives: always while follow is on, otherwise only while parked at
        // the bottom.
        let deps = FollowDeps {
            last_id: self.rows.last().map(|row| row.id()),
            follow: ui.follow,
        };
        if self.follow_deps != Some(deps) {
            self.follow_deps = Some(deps);
            if let Some(last) = deps.last_id {
                if deps.follow {
                    dirty |= ui.select([last], Some(last));
                }
                if deps.follow || at_bottom {
                    self.reveal = Some(Reveal::End);
                }
            }
        }

        // A row selected from elsewhere (the command bar, a verb) is brought into view.
        // It runs after the follow effect, so its scroll is the one that stays, as the
        // app's second `scroll_to_item` replaces the first.
        let focused = ui.focused_id;
        if self.seen_focus != Some(focused) {
            self.seen_focus = Some(focused);
            if !ui.follow {
                if let Some(index) = focused.and_then(|id| self.index_of(id)) {
                    self.reveal = Some(Reveal::Row(index));
                }
            }
        }

        // The detail shows the focused row from its top; a line's data is its tree.
        if self.detail_for != focused {
            self.detail_for = focused;
            self.detail_offset = 0;
            dirty = true;
        }
        if self.tree_for != Some((focused, flows.trace_version)) {
            self.tree_for = Some((focused, flows.trace_version));
            match focused
                .and_then(|id| flows.trace_lines.get(&id))
                .and_then(line_data)
            {
                Some(text) => dirty |= self.tree.set_text(&text),
                None => self.tree.unmount(),
            }
        }

        // The field shows the store's text, whoever set it (`trace <text>`, Esc).
        if self.text.text() != ui.trace_filter.text {
            self.text.set_text(ui.trace_filter.text.clone());
            dirty = true;
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::flow::{FlowEvent, FlowSource, FlowState};
    use serde_json::json;

    fn flow(id: u64, url: &str, status: Option<u16>) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: url.into(),
            scheme: "http".into(),
            host: "a.test".into(),
            path: format!("/{id}"),
            client: "curl".into(),
            client_addr: "127.0.0.1:1".into(),
            status,
            state: if status.is_some() {
                FlowState::Completed
            } else {
                FlowState::Pending
            },
            started_at: 0,
            duration_ms: None,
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

    fn line(id: u64, level: TraceLevel, tag: Option<&str>, message: &str) -> TraceLine {
        TraceLine {
            id,
            time: 0,
            level,
            tag: tag.map(Into::into),
            message: message.into(),
            data: None,
            client: "app".into(),
            client_addr: "127.0.0.1:2".into(),
        }
    }

    fn store() -> Flows {
        let mut flows = Flows::default();
        let _ = flows.apply(vec![
            FlowEvent::Upsert {
                flows: vec![
                    flow(2, "http://a.test/cart", Some(200)),
                    flow(5, "http://a.test/pay", Some(404)),
                ],
            },
            FlowEvent::TraceLines {
                lines: vec![
                    line(1, TraceLevel::Info, Some("flags"), "new checkout is on"),
                    line(3, TraceLevel::Warn, None, "cart slow"),
                    {
                        let mut l = line(4, TraceLevel::Debug, Some("pay"), "{\"n\":1}");
                        l.data = Some(json!({"n": 1.0}));
                        l
                    },
                    line(6, TraceLevel::Error, Some("pay"), "declined"),
                ],
            },
        ]);
        flows
    }

    fn ids(rows: &[TraceRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                TraceRow::Line(id) => format!("L{id}"),
                TraceRow::Request(id) => format!("F{id}"),
            })
            .collect()
    }

    #[test]
    fn lines_and_flows_merge_in_the_order_they_happened() {
        let flows = store();
        let order = line_order(&flows.trace_lines);
        assert_eq!(order, [1, 3, 4, 6]);
        let rows = trace_rows(&flows, &order, &TraceFilter::default());
        assert_eq!(ids(&rows), ["L1", "F2", "L3", "L4", "F5", "L6"]);
        let lines_only = TraceFilter {
            show_requests: false,
            ..TraceFilter::default()
        };
        assert_eq!(
            ids(&trace_rows(&flows, &order, &lines_only)),
            ["L1", "L3", "L4", "L6"]
        );
    }

    #[test]
    fn levels_and_tags_pick_lines_and_leave_flows_alone() {
        let flows = store();
        let order = line_order(&flows.trace_lines);
        let filter = TraceFilter {
            levels: vec![TraceLevel::Warn, TraceLevel::Error],
            ..TraceFilter::default()
        };
        assert_eq!(
            ids(&trace_rows(&flows, &order, &filter)),
            ["F2", "L3", "F5", "L6"]
        );
        // A line without a tag goes once a tag is chosen.
        let filter = TraceFilter {
            tags: vec!["pay".into()],
            ..TraceFilter::default()
        };
        assert_eq!(
            ids(&trace_rows(&flows, &order, &filter)),
            ["F2", "L4", "F5", "L6"]
        );
    }

    #[test]
    fn the_text_finds_messages_tags_data_urls_and_statuses() {
        let flows = store();
        let order = line_order(&flows.trace_lines);
        let text = |text: &str| TraceFilter {
            text: text.into(),
            ..TraceFilter::default()
        };
        assert_eq!(
            ids(&trace_rows(&flows, &order, &text(" CART "))),
            ["F2", "L3"]
        );
        assert_eq!(ids(&trace_rows(&flows, &order, &text("flags"))), ["L1"]);
        // The data as JSON.stringify writes it: 1, not 1.0.
        assert_eq!(ids(&trace_rows(&flows, &order, &text("\"n\":1}"))), ["L4"]);
        assert_eq!(ids(&trace_rows(&flows, &order, &text("404"))), ["F5"]);
        assert_eq!(
            ids(&trace_rows(&flows, &order, &text("app"))),
            ["L1", "L3", "L4", "L6"]
        );
    }

    #[test]
    fn tags_are_offered_in_the_order_they_first_appeared() {
        let flows = store();
        let order = line_order(&flows.trace_lines);
        let seen = seen_tags(&flows, &order);
        assert_eq!(seen, ["flags", "pay"]);
        assert_eq!(
            offered_tags(&seen, &["gone".into(), "pay".into()]),
            ["flags", "pay", "gone"]
        );
        assert_eq!(toggle_tag(&["a".into()], "b"), ["a", "b"]);
        assert!(toggle_tag(&["a".into()], "a").is_empty());
    }

    #[test]
    fn a_level_chip_switches_its_own_level_and_never_shows_nothing() {
        use TraceLevel::*;
        assert_eq!(toggle_level(&[], Info), [Debug, Warn, Error]);
        assert!(toggle_level(&[Debug, Warn, Error], Info).is_empty());
        assert!(toggle_level(&[Warn], Warn).is_empty());
        assert_eq!(toggle_level(&[Error], Debug), [Debug, Error]);
        assert!(level_lit(&[], Warn));
        assert!(!level_lit(&[Error], Warn));
    }

    #[test]
    fn the_flow_before_is_the_newest_with_a_smaller_id() {
        let flows = store();
        assert_eq!(flow_before(&flows, 1).map(|f| f.id), None);
        assert_eq!(flow_before(&flows, 3).map(|f| f.id), Some(2));
        assert_eq!(flow_before(&flows, 6).map(|f| f.id), Some(5));
    }

    #[test]
    fn the_sender_names_a_paired_device() {
        let list: DeviceList = serde_json::from_value(json!({
            "token": "t",
            "devices": [{"ip": "192.168.1.44", "name": "Pixel 8", "pairedAt": 0},
                        {"ip": "192.168.1.45", "name": "", "pairedAt": 0}]
        }))
        .unwrap();
        assert_eq!(
            sender("192.168.1.44", "", Some(&list)),
            "from 192.168.1.44 (Pixel 8)"
        );
        assert_eq!(sender("192.168.1.45", "", Some(&list)), "from 192.168.1.45");
        assert_eq!(sender("app", "127.0.0.1:5", None), "from app (127.0.0.1:5)");
        assert_eq!(sender("app", "app", None), "from app");
    }

    #[test]
    fn the_status_bar_counts_as_en_us_writes_them() {
        assert_eq!(
            status_counts(3, 3, 0),
            "3 trace lines · the newest 10,000 are kept · clear removes them with the flows"
        );
        assert_eq!(
            status_counts(1, 12_345, 2),
            "2 selected · 1 of 12,345 trace lines · the newest 10,000 are kept · clear removes them with the flows"
        );
        assert!(status_counts(1, 1, 1).starts_with("1 trace line ·"));
    }

    #[test]
    fn data_is_written_as_json_stringify_writes_it() {
        assert_eq!(
            js_stringify(&json!({"a": [1.0, 2.5, null], "b": "x\"y"})),
            r#"{"a":[1,2.5,null],"b":"x\"y"}"#
        );
        let mut l = line(1, TraceLevel::Info, None, "");
        assert_eq!(line_data(&l), None);
        l.data = Some(Value::Null);
        assert_eq!(line_data(&l), None);
    }

    #[test]
    fn the_state_follows_the_newest_row_and_starts_over_off_trace() {
        let flows = store();
        let mut ui = Ui::new(&crate::prefs::Prefs::unavailable());
        let mut state = TraceState::default();
        assert!(!state.refresh(&flows, &mut ui));
        let _ = ui.set_view(View::Trace);
        let _ = ui.set_follow(true);
        assert!(state.refresh(&flows, &mut ui));
        assert_eq!(ui.focused_id, Some(6));
        assert_eq!(state.reveal, Some(Reveal::End));
        assert_eq!(state.shown_lines(), 4);
        // Leaving Trace drops what the screen kept.
        state.offset = 3;
        let _ = ui.set_view(View::Capture);
        let _ = state.refresh(&flows, &mut ui);
        assert_eq!(state.offset, 0);
        assert!(state.rows().is_empty());
    }
}
