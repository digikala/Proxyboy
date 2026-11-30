//! What the flow table keeps, from the fields and the pure functions of
//! `crates/proxyboy-app/src/views/flow_table.rs` (FlowTable.tsx): the columns, the
//! sort, the stored layout, the rows in their order, the scroll offset and the effects
//! (follow new traffic, bring a flow focused from elsewhere into view). The view
//! (`views/flow_table.rs`) draws from it and turns input into calls here.
//!
//! The app's widths are pixels; a terminal's are columns. Which optional columns are
//! shown is the app's `flowColumns` (`shown`), read and written with the app's keys;
//! the widths the user gave in columns are stored under `tui.flowColumns`, so the app's
//! pixel widths under `flowColumns` are written back as they were.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use proxyboy_core::flow::FlowTag;
use proxyboy_core::FlowSummary;
use proxyboy_logic::diff_parts::ComparePart;
use proxyboy_logic::filters::short_type;

use super::derived::VisibleFlows;
use super::flows::Flows;
use super::ui::{DetailLayout, Ui, View};
use crate::prefs::Prefs;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColumnKey {
    Id,
    Rule,
    Method,
    Status,
    Host,
    Path,
    Client,
    Type,
    RequestSize,
    ResponseSize,
    DurationMs,
    StartedAt,
}

impl ColumnKey {
    /// The key the TSX uses, as stored in `flowColumns`.
    pub fn id(self) -> &'static str {
        match self {
            ColumnKey::Id => "id",
            ColumnKey::Rule => "rule",
            ColumnKey::Method => "method",
            ColumnKey::Status => "status",
            ColumnKey::Host => "host",
            ColumnKey::Path => "path",
            ColumnKey::Client => "client",
            ColumnKey::Type => "type",
            ColumnKey::RequestSize => "requestSize",
            ColumnKey::ResponseSize => "responseSize",
            ColumnKey::DurationMs => "durationMs",
            ColumnKey::StartedAt => "startedAt",
        }
    }
}

pub struct Column {
    pub key: ColumnKey,
    pub label: &'static str,
    /// The column's name in the menu that shows and hides it; set on the ones that can
    /// be hidden.
    pub optional: Option<&'static str>,
    pub right: bool,
    /// Starting width in columns: the app's pixels at a 12 px mono cell, rounded up to
    /// what the widest value takes. HOST starts as a share of the free room instead,
    /// and PATH always is one.
    pub width: Option<u16>,
}

const fn column(key: ColumnKey, label: &'static str, width: Option<u16>) -> Column {
    Column {
        key,
        label,
        optional: None,
        right: false,
        width,
    }
}

// In the order they are drawn. HOST and PATH share the room that is left until the user
// gives one of them a width; then it becomes a fixed track and the other keeps flowing.
pub const COLUMNS: [Column; 12] = [
    column(ColumnKey::Id, "#", Some(5)),
    column(ColumnKey::Method, "Method", Some(7)),
    column(ColumnKey::Status, "Code", Some(4)),
    column(ColumnKey::Host, "Host", None),
    column(ColumnKey::Path, "Path", None),
    column(ColumnKey::Rule, "Rule", Some(10)),
    Column {
        optional: Some("Client"),
        ..column(ColumnKey::Client, "Client", Some(14))
    },
    column(ColumnKey::Type, "Type", Some(5)),
    Column {
        optional: Some("Request size"),
        right: true,
        ..column(ColumnKey::RequestSize, "Sent", Some(8))
    },
    Column {
        right: true,
        ..column(ColumnKey::ResponseSize, "Size", Some(8))
    },
    Column {
        right: true,
        ..column(ColumnKey::DurationMs, "Time", Some(8))
    },
    Column {
        optional: Some("Start time"),
        ..column(ColumnKey::StartedAt, "Started", Some(12))
    },
];

/// The column a row's rule bar sits in, at the left (the app's 2 px bar in its 14 px
/// padding).
pub const BAR: u16 = 1;
/// `gap-2` between columns, and before the first (after the bar).
pub const COLUMN_GAP: u16 = 1;
/// The padding at the right.
pub const RIGHT_PADDING: u16 = 1;
// Floors of the two flowing columns. No column is dropped for room, so these are what
// HOST and PATH keep when the table is narrow and scrolls sideways.
pub const HOST_MIN_WIDTH: u16 = 10;
pub const PATH_MIN_WIDTH: u16 = 12;
pub const MIN_COLUMN_WIDTH: u16 = 3;
pub const MAX_COLUMN_WIDTH: u16 = 300;
const LAYOUT_KEY: &str = "flowColumns";

pub fn clamp_width(width: i32) -> u16 {
    width.clamp(MIN_COLUMN_WIDTH as i32, MAX_COLUMN_WIDTH as i32) as u16
}

/// Which columns are shown and how wide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Widths the user has set, in columns; a column without one has its starting width.
    pub widths: HashMap<ColumnKey, u16>,
    /// The optional columns that are shown.
    pub shown: Vec<ColumnKey>,
    /// The app's pixel widths from `flowColumns`, written back untouched.
    app_widths: serde_json::Map<String, serde_json::Value>,
}

/// `loadLayout`'s `shown`: kept to the optional columns, in the order they are drawn.
fn load_shown(stored: &serde_json::Map<String, serde_json::Value>) -> Vec<ColumnKey> {
    let Some(serde_json::Value::Array(shown)) = stored.get("shown") else {
        return Vec::new();
    };
    COLUMNS
        .iter()
        .filter(|c| {
            c.optional.is_some() && shown.iter().any(|key| key.as_str() == Some(c.key.id()))
        })
        .map(|c| c.key)
        .collect()
}

fn object(stored: Option<&str>) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::from_str::<serde_json::Value>(stored.unwrap_or("{}")) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    }
}

/// `loadLayout`: the app's `flowColumns` for what is shown, `tui.flowColumns` for the
/// widths in columns; anything unreadable is the starting layout.
pub fn load_layout(shared: Option<&str>, tui: Option<&str>) -> Layout {
    let shared = object(shared);
    let mut layout = Layout {
        shown: load_shown(&shared),
        ..Layout::default()
    };
    if let Some(serde_json::Value::Object(widths)) = shared.get("widths") {
        layout.app_widths = widths.clone();
    }
    if let Some(serde_json::Value::Object(widths)) = object(tui).get("widths") {
        for column in &COLUMNS {
            if let Some(width) = widths.get(column.key.id()).and_then(|w| w.as_f64()) {
                if width.is_finite() {
                    layout
                        .widths
                        .insert(column.key, clamp_width(width.round() as i32));
                }
            }
        }
    }
    layout
}

impl Layout {
    /// What the app's `save` writes under `flowColumns`: its own widths as they were,
    /// and what is shown.
    pub fn shared_json(&self) -> String {
        let shown: Vec<&str> = self.shown.iter().map(|key| key.id()).collect();
        serde_json::json!({ "widths": self.app_widths, "shown": shown }).to_string()
    }

    /// The widths in columns, under `tui.flowColumns`.
    pub fn tui_json(&self) -> String {
        let mut widths = serde_json::Map::new();
        for column in &COLUMNS {
            if let Some(&width) = self.widths.get(&column.key) {
                widths.insert(column.key.id().into(), width.into());
            }
        }
        serde_json::json!({ "widths": widths }).to_string()
    }

    fn width_of(&self, column: &Column) -> Option<u16> {
        self.widths.get(&column.key).copied().or(column.width)
    }

    /// The track's floor: a flowing column has no width until it is resized.
    fn floor_of(&self, column: &Column) -> u16 {
        self.width_of(column)
            .unwrap_or(if column.key == ColumnKey::Path {
                PATH_MIN_WIDTH
            } else {
                HOST_MIN_WIDTH
            })
    }

    /// The columns drawn, in their order. Short of the full table's width (ARCHITECTURE.md
    /// D6) the optional ones stay hidden whatever is stored.
    pub fn visible(&self, full_table: bool) -> Vec<&'static Column> {
        COLUMNS
            .iter()
            .filter(|c| c.optional.is_none() || (full_table && self.shown.contains(&c.key)))
            .collect()
    }

    /// `--flow-min-width`: every chosen column is always there, so a table too narrow
    /// for them scrolls sideways.
    pub fn min_width(&self, columns: &[&Column]) -> u16 {
        columns
            .iter()
            .map(|c| self.floor_of(c) + COLUMN_GAP)
            .sum::<u16>()
            + BAR
            + RIGHT_PADDING
    }

    /// The tracks resolved for a row `row_width` wide, as the app's grid sizes them:
    /// fixed tracks keep their width, the flowing ones share what is left by their
    /// fractions (HOST 1, PATH 1.4), none below its floor. Whole columns: what rounding
    /// leaves over goes to PATH.
    pub fn track_widths(&self, columns: &[&Column], row_width: u16) -> Vec<u16> {
        let gaps = COLUMN_GAP * columns.len() as u16 + BAR + RIGHT_PADDING;
        let available = row_width.saturating_sub(gaps) as f32;
        let mut widths: Vec<Option<f32>> = columns
            .iter()
            .map(|c| self.width_of(c).map(f32::from))
            .collect();
        let fraction = |c: &Column| if c.key == ColumnKey::Path { 1.4 } else { 1. };
        loop {
            let fixed: f32 = widths.iter().flatten().sum();
            let flowing: Vec<usize> = (0..columns.len())
                .filter(|&i| widths[i].is_none())
                .collect();
            if flowing.is_empty() {
                break;
            }
            let total: f32 = flowing.iter().map(|&i| fraction(columns[i])).sum();
            let unit = (available - fixed) / total;
            // A track whose share is under its floor is held at the floor, and the rest
            // share again.
            let under: Vec<usize> = flowing
                .iter()
                .copied()
                .filter(|&i| unit * fraction(columns[i]) < f32::from(self.floor_of(columns[i])))
                .collect();
            if under.is_empty() {
                for i in flowing {
                    widths[i] = Some((unit * fraction(columns[i])).floor());
                }
                break;
            }
            for i in under {
                widths[i] = Some(f32::from(self.floor_of(columns[i])));
            }
        }
        let mut out: Vec<u16> = widths.into_iter().map(|w| w.unwrap_or(0.) as u16).collect();
        let used: u16 = out.iter().sum();
        let flowing_path = columns
            .iter()
            .position(|c| c.key == ColumnKey::Path && !self.widths.contains_key(&c.key));
        if let Some(path) = flowing_path {
            out[path] += (available as u16).saturating_sub(used);
        }
        out
    }
}

/// What the table is sorted by; the starting one is arrival order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: ColumnKey,
    pub ascending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Sort {
            key: ColumnKey::Id,
            ascending: true,
        }
    }
}

impl Sort {
    /// `toggleSort`: the same column turns around, another starts ascending.
    pub fn toggled(self, key: ColumnKey) -> Sort {
        if self.key == key {
            Sort {
                key,
                ascending: !self.ascending,
            }
        } else {
            Sort {
                key,
                ascending: true,
            }
        }
    }
}

/// `TOOL_OF_TAG`.
pub fn tool_name(tag: FlowTag) -> &'static str {
    match tag {
        FlowTag::Mock => "mock",
        FlowTag::Redirect => "redirect",
        FlowTag::Script => "script",
        FlowTag::Expose => "expose",
    }
}

/// A column's value for sorting: a number, a text, or nothing (which sorts last).
#[derive(Debug, PartialEq, PartialOrd)]
enum SortValue {
    Number(f64),
    Text(String),
    Null,
}

fn sort_value(key: ColumnKey, flow: &FlowSummary) -> SortValue {
    let number = |n: u64| SortValue::Number(n as f64);
    let maybe = |n: Option<u64>| n.map_or(SortValue::Null, number);
    match key {
        ColumnKey::Id => number(flow.id),
        ColumnKey::Method => SortValue::Text(flow.method.clone()),
        ColumnKey::Status => maybe(flow.status.map(u64::from)),
        ColumnKey::Host => SortValue::Text(flow.host.clone()),
        ColumnKey::Path => SortValue::Text(flow.path.clone()),
        ColumnKey::Rule => SortValue::Text(
            flow.tags
                .iter()
                .map(|tag| tool_name(*tag))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        ColumnKey::Client => SortValue::Text(flow.client.clone()),
        ColumnKey::Type => SortValue::Text(short_type(flow)),
        ColumnKey::RequestSize => number(flow.request_size),
        ColumnKey::ResponseSize => maybe(flow.response_size),
        ColumnKey::DurationMs => maybe(flow.duration_ms),
        ColumnKey::StartedAt => number(flow.started_at),
    }
}

/// The rows in the chosen order (FlowTable.tsx `rows`): arrival order or its reverse by
/// `#`; otherwise by the column's value, empty values last either way, ties by arrival.
pub fn sort_rows(ids: &[u64], flows: &Flows, sort: Sort) -> Vec<u64> {
    if sort.key == ColumnKey::Id {
        return if sort.ascending {
            ids.to_vec()
        } else {
            ids.iter().rev().copied().collect()
        };
    }
    let mut keyed: Vec<(SortValue, u64)> = ids
        .iter()
        .filter_map(|id| flows.by_id.get(id))
        .map(|flow| (sort_value(sort.key, flow), flow.id))
        .collect();
    keyed.sort_by(|(x, a), (y, b)| {
        if x == y {
            return a.cmp(b);
        }
        match (x, y) {
            (SortValue::Null, _) => Ordering::Greater,
            (_, SortValue::Null) => Ordering::Less,
            _ => {
                let order = x.partial_cmp(y).unwrap_or(Ordering::Equal);
                if sort.ascending {
                    order
                } else {
                    order.reverse()
                }
            }
        }
    });
    keyed.into_iter().map(|(_, id)| id).collect()
}

/// The verbs of the row menu that make a rule from a flow (`FlowVerb` of the app's
/// commands.rs, without Diff, which the menu offers as its own two entries).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowVerb {
    Mock,
    Redirect,
    Script,
}

/// What an item of the table's menus does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowCommand {
    CopyUrl(String),
    CopyCurl(u64),
    CopyResponseBody(u64),
    Diff([u64; 2], ComparePart),
    Verb(FlowVerb, u64),
    TogglePin(String),
    Delete(Vec<u64>),
    ToggleColumn(ColumnKey),
}

/// What waits for a flow's detail from the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetailFor {
    Curl,
    ResponseBody,
    Mock,
}

/// Where the list has to scroll once the viewport's height is known (at the next draw).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// The last row at the bottom (`ScrollStrategy::Bottom`).
    End,
    /// Just far enough to show the row (`ScrollStrategy::Nearest`).
    Row(usize),
}

/// The effects' dependencies, compared with what they last ran for (the TSX's
/// `useEffect` deps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FollowDeps {
    last_id: Option<u64>,
    follow: bool,
    follows_tail: bool,
}

/// A column edge being dragged: the column, its width when it started and the pointer's
/// column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resizing {
    pub key: ColumnKey,
    pub from: u16,
    pub start_x: u16,
}

/// How long a second press on an edge counts as a double click, in ticks.
pub const DOUBLE_CLICK_TICKS: u64 = 4;

#[derive(Default)]
pub struct TableState {
    pub sort: Sort,
    pub layout: Layout,
    /// The visible flows in the chosen order, and what they were built from.
    rows: Rc<Vec<u64>>,
    /// Held, so the visible list it came from is told apart by identity.
    rows_from: Option<(Rc<Vec<u64>>, Sort)>,
    /// The first row drawn, and how many rows the body had at the last draw.
    pub offset: usize,
    pub height: usize,
    /// The first column drawn, when the chosen columns are wider than the table.
    pub first_column: usize,
    pub reveal: Option<Reveal>,
    /// Whether capture is shown: a remount starts again with arrival order, the top of
    /// the list and the effects run afresh.
    mounted: bool,
    /// The inspector layout the table was mounted under.
    mounted_layout: Option<DetailLayout>,
    follow_deps: Option<FollowDeps>,
    /// The focused id the scroll-into-view effect last ran for.
    seen_focus: Option<Option<u64>>,
    pub resizing: Option<Resizing>,
    /// The edge last pressed and when, to tell a double click.
    pub edge_press: Option<(ColumnKey, u64)>,
    /// Flows whose detail was asked for, and why.
    pub waiting: Vec<(u64, DetailFor)>,
    /// The columns as last drawn: key, first column on screen and width.
    pub drawn: Vec<(ColumnKey, u16, u16)>,
}

impl TableState {
    pub fn new(prefs: &Prefs) -> Self {
        Self {
            layout: load_layout(
                prefs.read(LAYOUT_KEY).as_deref(),
                prefs.read_tui(LAYOUT_KEY).as_deref(),
            ),
            ..Self::default()
        }
    }

    pub fn rows(&self) -> &Rc<Vec<u64>> {
        &self.rows
    }

    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|row| *row == id)
    }

    /// The view left capture: the menu and a drag go with the table.
    pub fn unmount(&mut self) {
        self.mounted = false;
        self.resizing = None;
    }

    /// `at_bottom`: within two rows of the end, measured as the list was drawn.
    fn at_bottom(&self) -> bool {
        let max = self.rows.len().saturating_sub(self.height);
        max.saturating_sub(self.offset) < 2
    }

    /// Brings the rows up to date and runs the effects of the TSX: follow new traffic,
    /// and bring a flow focused from elsewhere into view. True when the selection moved;
    /// what makes the rows change (flows, filters, the sort) has marked the screen
    /// already, and the scroll waits for the draw.
    #[must_use]
    pub fn refresh(&mut self, flows: &Flows, ui: &mut Ui, visible: &mut VisibleFlows) -> bool {
        if ui.view != View::Capture {
            self.unmount();
            return false;
        }
        let mut dirty = false;
        // App.tsx keys the inspector's Splitter by the layout, so another layout mounts
        // the table afresh; closing the inspector does not.
        let remount = !self.mounted || self.mounted_layout != Some(ui.detail_layout);
        self.mounted_layout = Some(ui.detail_layout);
        if remount {
            self.mounted = true;
            self.sort = Sort::default();
            self.follow_deps = None;
            self.seen_focus = None;
            self.offset = 0;
            self.first_column = 0;
        }
        // `atBottom` is measured as the list was before the new rows (`onScroll`); a new
        // list starts there.
        let at_bottom = remount || self.at_bottom();

        let _ = visible.refresh(flows, ui);
        let current = self
            .rows_from
            .as_ref()
            .is_some_and(|(ids, sort)| Rc::ptr_eq(ids, visible.ids()) && *sort == self.sort);
        if !current {
            self.rows = Rc::new(sort_rows(visible.ids(), flows, self.sort));
            self.rows_from = Some((visible.ids().clone(), self.sort));
        }

        // Follow new traffic: always while follow is on, otherwise only while parked at
        // the bottom.
        let deps = FollowDeps {
            last_id: self.rows.last().copied(),
            follow: ui.follow,
            follows_tail: self.sort == Sort::default(),
        };
        if self.follow_deps != Some(deps) {
            self.follow_deps = Some(deps);
            if let (Some(last), true) = (deps.last_id, deps.follows_tail) {
                if ui.follow {
                    dirty |= ui.select([last], Some(last));
                    self.reveal = Some(Reveal::End);
                } else if at_bottom {
                    self.reveal = Some(Reveal::End);
                }
            }
        }

        // A flow opened from elsewhere (a rule's last flows, a trace line) is brought
        // into view.
        let focused = ui.focused_id;
        if self.seen_focus != Some(focused) {
            self.seen_focus = Some(focused);
            // The later scroll wins, as in the app: a flow opened from elsewhere is shown
            // even when capture was just remounted at its end.
            if let Some(index) = focused.and_then(|id| self.index_of(id)) {
                self.reveal = Some(Reveal::Row(index));
            }
        }
        dirty
    }

    /// The offset for a body of `height` rows, with what waited for the height applied.
    pub fn settle_offset(&mut self, height: usize) {
        self.height = height;
        let len = self.rows.len();
        match self.reveal.take() {
            Some(Reveal::End) => self.offset = len.saturating_sub(height),
            Some(Reveal::Row(row)) => {
                self.offset = crate::widgets::reveal::nearest(self.offset, height, row)
            }
            None => {}
        }
        self.offset = self.offset.min(len.saturating_sub(height));
    }

    /// Scrolls by `rows` (negative is up), within the list.
    pub fn scroll_by(&mut self, rows: isize) {
        let max = self.rows.len().saturating_sub(self.height);
        self.offset = self.offset.saturating_add_signed(rows).min(max);
    }

    pub fn toggle_sort(&mut self, key: ColumnKey) {
        self.sort = self.sort.toggled(key);
    }

    /// Shows or hides an optional column; written to the app's `flowColumns`.
    pub fn toggle_column(&mut self, key: ColumnKey, prefs: &mut Prefs) {
        match self.layout.shown.iter().position(|k| *k == key) {
            Some(at) => {
                self.layout.shown.remove(at);
            }
            None => self.layout.shown.push(key),
        }
        prefs.write(LAYOUT_KEY, &self.layout.shared_json());
    }

    /// A column's width while its edge is dragged; saved when the drag ends.
    pub fn set_width(&mut self, key: ColumnKey, width: u16) -> bool {
        let width = clamp_width(width as i32);
        self.layout.widths.insert(key, width) != Some(width)
    }

    pub fn save_widths(&self, prefs: &mut Prefs) {
        prefs.write_tui(LAYOUT_KEY, &self.layout.tui_json());
    }

    /// A double click on the edge: the column goes back to its starting width.
    pub fn reset_width(&mut self, key: ColumnKey, prefs: &mut Prefs) {
        self.layout.widths.remove(&key);
        self.save_widths(prefs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow as any_flow;
    use proxyboy_core::flow::FlowEvent;

    fn flow(id: u64, host: &str, status: Option<u16>, duration: Option<u64>) -> FlowSummary {
        FlowSummary {
            duration_ms: duration,
            ..any_flow(id, host, "http", status)
        }
    }

    fn flows(list: Vec<FlowSummary>) -> Flows {
        let mut flows = Flows::default();
        let _ = flows.apply(vec![FlowEvent::Upsert { flows: list }]);
        flows
    }

    #[test]
    fn rows_sort_by_value_with_empty_values_last_and_ties_by_arrival() {
        let flows = flows(vec![
            flow(1, "b.test", Some(404), None),
            flow(2, "a.test", None, Some(30)),
            flow(3, "b.test", Some(200), Some(10)),
            flow(4, "a.test", Some(200), Some(30)),
        ]);
        let ids = [1, 2, 3, 4];
        let by = |key, ascending| sort_rows(&ids, &flows, Sort { key, ascending });
        assert_eq!(by(ColumnKey::Id, true), [1, 2, 3, 4]);
        assert_eq!(by(ColumnKey::Id, false), [4, 3, 2, 1]);
        assert_eq!(by(ColumnKey::Status, true), [3, 4, 1, 2]);
        assert_eq!(by(ColumnKey::Status, false), [1, 3, 4, 2]);
        assert_eq!(by(ColumnKey::Host, true), [2, 4, 1, 3]);
        assert_eq!(by(ColumnKey::Host, false), [1, 3, 2, 4]);
        assert_eq!(by(ColumnKey::DurationMs, false), [2, 4, 3, 1]);
    }

    #[test]
    fn a_header_click_turns_its_own_column_and_starts_another_ascending() {
        let sort = Sort::default().toggled(ColumnKey::Id);
        assert!(!sort.ascending && sort.key == ColumnKey::Id);
        assert_eq!(
            sort.toggled(ColumnKey::Host),
            Sort {
                key: ColumnKey::Host,
                ascending: true
            }
        );
    }

    #[test]
    fn the_stored_layout_keeps_the_apps_widths_and_reads_ours() {
        let layout = load_layout(
            Some(r#"{"widths":{"host":140,"path":180.5},"shown":["startedAt","host","client"]}"#),
            Some(r#"{"widths":{"host":1,"path":20.4,"method":"x","nope":3,"id":99999}}"#),
        );
        assert_eq!(layout.widths[&ColumnKey::Host], MIN_COLUMN_WIDTH);
        assert_eq!(layout.widths[&ColumnKey::Path], 20);
        assert_eq!(layout.widths[&ColumnKey::Id], MAX_COLUMN_WIDTH);
        assert!(!layout.widths.contains_key(&ColumnKey::Method));
        // Only optional columns, in the order they are drawn.
        assert_eq!(layout.shown, [ColumnKey::Client, ColumnKey::StartedAt]);
        let shared: serde_json::Value = serde_json::from_str(&layout.shared_json()).unwrap();
        assert_eq!(shared["widths"]["host"], serde_json::json!(140));
        assert_eq!(shared["widths"]["path"], serde_json::json!(180.5));
        assert_eq!(shared["shown"], serde_json::json!(["client", "startedAt"]));
        let tui: serde_json::Value = serde_json::from_str(&layout.tui_json()).unwrap();
        assert_eq!(tui["widths"]["path"], serde_json::json!(20));
        assert_eq!(load_layout(Some("not json"), None), Layout::default());
        assert_eq!(load_layout(None, None), Layout::default());
    }

    #[test]
    fn optional_columns_show_only_in_the_full_table() {
        let layout = Layout {
            shown: vec![ColumnKey::Client],
            ..Layout::default()
        };
        assert_eq!(layout.visible(false).len(), 9);
        let wide: Vec<_> = layout.visible(true).iter().map(|c| c.key).collect();
        assert!(wide.contains(&ColumnKey::Client));
        assert_eq!(wide.len(), 10);
    }

    #[test]
    fn host_and_path_share_the_free_room_and_keep_their_floors() {
        let layout = Layout::default();
        let columns = layout.visible(true);
        let fixed = 5 + 7 + 4 + 10 + 5 + 8 + 8;
        let min = layout.min_width(&columns);
        assert_eq!(min, fixed + 10 + 12 + 9 + 2);
        // Room to spare: the 48 left is shared 1 : 1.4, the rounding to PATH.
        let widths = layout.track_widths(&columns, min + 26);
        assert_eq!((widths[3], widths[4]), (20, 28));
        // Little room: PATH's share would be under its floor, so it holds it.
        let widths = layout.track_widths(&columns, min + 1);
        assert_eq!((widths[3], widths[4]), (10, 13));
        // Too narrow: both at their floors (the table scrolls sideways).
        let widths = layout.track_widths(&columns, min - 10);
        assert_eq!((widths[3], widths[4]), (10, 12));
        // Every row is exactly as wide as asked once there is room.
        for width in min..min + 80 {
            let total: u16 = layout.track_widths(&columns, width).iter().sum();
            assert_eq!(total + 9 + 2, width);
        }
    }

    #[test]
    fn a_resized_flowing_column_becomes_a_fixed_track() {
        let layout = Layout {
            widths: HashMap::from([(ColumnKey::Host, 15)]),
            ..Layout::default()
        };
        let columns = layout.visible(false);
        let min = layout.min_width(&columns);
        let widths = layout.track_widths(&columns, min + 10);
        assert_eq!((widths[3], widths[4]), (15, 22));
    }

    #[test]
    fn another_inspector_layout_mounts_the_table_afresh() {
        let flows = flows(vec![flow(1, "b.test", None, None)]);
        let mut ui = Ui::new(&Prefs::unavailable());
        let mut visible = VisibleFlows::default();
        let mut table = TableState::default();
        let _ = table.refresh(&flows, &mut ui, &mut visible);
        table.toggle_sort(ColumnKey::Host);
        let _ = table.refresh(&flows, &mut ui, &mut visible);
        // Closing the inspector keeps the table where it is.
        let _ = ui.close_detail();
        let _ = table.refresh(&flows, &mut ui, &mut visible);
        assert_eq!(table.sort.key, ColumnKey::Host);
        let _ = ui.set_detail_layout(DetailLayout::Bottom);
        let _ = table.refresh(&flows, &mut ui, &mut visible);
        assert_eq!(table.sort, Sort::default());
        // So does leaving capture and coming back.
        table.toggle_sort(ColumnKey::Host);
        let _ = ui.set_view(View::Trace);
        let _ = table.refresh(&flows, &mut ui, &mut visible);
        let _ = ui.set_view(View::Capture);
        let _ = table.refresh(&flows, &mut ui, &mut visible);
        assert_eq!(table.sort, Sort::default());
    }
}
