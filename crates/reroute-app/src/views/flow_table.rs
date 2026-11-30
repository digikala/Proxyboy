//! `FlowTable` of `src/components/FlowTable.tsx`: the flows that pass the filters, one
//! row each, in a virtualised list. Sortable by any column, columns resizable (drag the
//! edge, double-click to reset, arrows on a focused edge) and three of them optional
//! (right-click the header), multi-selection with ⌘ and shift, the follow effect, rows a
//! rule changed marked in the rule's colour, a menu on each row, and the table's keys:
//! arrows, ⌘A, Space and Delete (the `FlowTable` key context, ARCHITECTURE.md §6).
//!
//! The visible flows (`useVisibleFlows` of `src/store/derived.ts`) are the memo in
//! `model::derived`, owned here as ARCHITECTURE.md §4 says; the frame's status bar
//! reads its length.
//!
//! The column layout is kept under `flowColumns` in ui-prefs.json, as the TSX kept it in
//! localStorage.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    actions, div, point, prelude::*, px, uniform_list, Action, AnyElement, App, Context,
    DragMoveEvent, Entity, FocusHandle, FontWeight, Hsla, KeyBinding, KeyBindingContextPredicate,
    KeyDownEvent, ListHorizontalSizingBehavior, MouseButton, MouseDownEvent, Orientation, Pixels,
    Point, Role, ScrollStrategy, StyledText, Subscription, TextRun, UniformListScrollHandle,
    WeakEntity, Window,
};
use gpui_component::scroll::Scrollbar;
use gpui_component::ElementExt as _;
use reroute_core::flow::{FlowState, FlowTag};
use reroute_core::FlowSummary;

use crate::assets;
use crate::bridge;
use crate::commands::{diff_flows, run_flow_verb, FlowVerb};
use crate::model::app::AppModel;
use crate::model::derived::VisibleFlows;
use crate::model::flows::Flows;
use crate::model::ui::{DetailLayout, Ui, View};
use crate::prefs::{read_stored, write_stored};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::context_menu::{ContextMenu, MenuEntry, MenuItem};
use crate::widgets::caption::tracked;
use crate::widgets::focus_ring;
use crate::widgets::icon;
use crate::widgets::reveal::{reveal, stop};
use crate::widgets::tooltip::tooltip;
use reroute_logic::diff_parts::ComparePart;
use reroute_logic::filters::short_type;
use reroute_logic::format::{format_bytes, format_clock_local, format_duration, to_curl};

actions!(
    flow_table,
    [
        /// Space: pause or resume capture, only while the table has focus.
        TogglePause,
        /// Delete or Backspace: remove the selected flows.
        RemoveSelected,
        /// ↓ and ↑: select the next or previous row.
        SelectNext,
        SelectPrevious,
        /// Shift-↓ and shift-↑: add the next or previous row to the selection.
        ExtendNext,
        ExtendPrevious,
        /// ⌘A: select every row.
        SelectAll,
    ]
);

const CONTEXT: &str = "FlowTable";
/// A column header's button: its chevron turns with its label on hover.
const HEADER_GROUP: &str = "flow-column-header";

/// The table's keys (FlowTable.tsx `onKeyDown`), in its own key context.
pub fn bindings(cx: &App) -> Vec<KeyBinding> {
    let predicate =
        Rc::new(KeyBindingContextPredicate::parse(CONTEXT).expect("a valid key context"));
    let bind = |keys: &str, action: Box<dyn Action>| {
        KeyBinding::load(keys, action, Some(predicate.clone()), false, None, cx)
            .expect("a valid keystroke")
    };
    // gpui matches modifiers exactly; the TSX looks at the key and at only some of the
    // modifiers, so every combination it accepts is bound.
    let mut bindings = Vec::new();
    let with = |mods: &[&str], key: &str| {
        let mut keys: Vec<&str> = mods.to_vec();
        keys.push(key);
        keys.join("-")
    };
    // ↑ and ↓ ignore every modifier but Shift.
    let others: [&[&str]; 8] = [
        &[],
        &["cmd"],
        &["ctrl"],
        &["alt"],
        &["cmd", "ctrl"],
        &["cmd", "alt"],
        &["ctrl", "alt"],
        &["cmd", "ctrl", "alt"],
    ];
    for mods in others {
        bindings.push(bind(&with(mods, "down"), Box::new(SelectNext)));
        bindings.push(bind(&with(mods, "up"), Box::new(SelectPrevious)));
        let mut shifted = mods.to_vec();
        shifted.push("shift");
        bindings.push(bind(&with(&shifted, "down"), Box::new(ExtendNext)));
        bindings.push(bind(&with(&shifted, "up"), Box::new(ExtendPrevious)));
    }
    // ⌘A or Ctrl+A, on any platform.
    for keys in ["cmd-a", "ctrl-a", "cmd-ctrl-a"] {
        bindings.push(bind(keys, Box::new(SelectAll)));
    }
    // Backspace and Delete, unless ⌘ or Ctrl is held.
    let free: [&[&str]; 4] = [&[], &["shift"], &["alt"], &["shift", "alt"]];
    for mods in free {
        for key in ["backspace", "delete"] {
            bindings.push(bind(&with(mods, key), Box::new(RemoveSelected)));
        }
    }
    // Space, unless ⌘, Ctrl or ⌥ is held.
    bindings.push(bind("space", Box::new(TogglePause)));
    bindings.push(bind("shift-space", Box::new(TogglePause)));
    bindings
}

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
    /// Starting width in pixels. HOST starts as a share of the free room instead, and
    /// PATH always is one.
    pub width: Option<f32>,
}

const fn column(key: ColumnKey, label: &'static str, width: Option<f32>) -> Column {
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
    column(ColumnKey::Id, "#", Some(40.)),
    column(ColumnKey::Method, "Method", Some(54.)),
    column(ColumnKey::Status, "Code", Some(40.)),
    column(ColumnKey::Host, "Host", None),
    column(ColumnKey::Path, "Path", None),
    column(ColumnKey::Rule, "Rule", Some(72.)),
    Column {
        optional: Some("Client"),
        ..column(ColumnKey::Client, "Client", Some(104.))
    },
    column(ColumnKey::Type, "Type", Some(48.)),
    Column {
        optional: Some("Request size"),
        right: true,
        ..column(ColumnKey::RequestSize, "Sent", Some(62.))
    },
    Column {
        right: true,
        ..column(ColumnKey::ResponseSize, "Size", Some(62.))
    },
    Column {
        right: true,
        ..column(ColumnKey::DurationMs, "Time", Some(64.))
    },
    Column {
        optional: Some("Start time"),
        ..column(ColumnKey::StartedAt, "Started", Some(92.))
    },
];

const ROW_HEIGHT: f32 = 26.;
const HEADER_HEIGHT: f32 = 28.;
const COLUMN_GAP: f32 = 8.;
const SIDE_PADDING: f32 = 14.;
// Floors of the two flowing columns. No column is dropped for room, so these are what
// HOST and PATH keep when the table is narrow and scrolls sideways.
const HOST_MIN_WIDTH: f32 = 120.;
const PATH_MIN_WIDTH: f32 = 200.;
const MIN_COLUMN_WIDTH: f32 = 32.;
const MAX_COLUMN_WIDTH: f32 = 2000.;
const LAYOUT_KEY: &str = "flowColumns";

/// Which columns are shown and how wide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Widths the user has set; a column without one has its starting width.
    pub widths: HashMap<ColumnKey, f32>,
    /// The optional columns that are shown.
    pub shown: Vec<ColumnKey>,
}

fn clamp_width(width: f32) -> f32 {
    width.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
}

/// `loadLayout`: what is stored, kept to known columns and sane widths; anything
/// unreadable is the starting layout.
pub fn load_layout(stored: Option<&str>) -> Layout {
    let mut layout = Layout::default();
    let Ok(serde_json::Value::Object(stored)) =
        serde_json::from_str::<serde_json::Value>(stored.unwrap_or("{}"))
    else {
        return layout;
    };
    if let Some(serde_json::Value::Object(widths)) = stored.get("widths") {
        for column in &COLUMNS {
            if let Some(width) = widths.get(column.key.id()).and_then(|w| w.as_f64()) {
                if width.is_finite() {
                    layout.widths.insert(column.key, clamp_width(width as f32));
                }
            }
        }
    }
    if let Some(serde_json::Value::Array(shown)) = stored.get("shown") {
        layout.shown = COLUMNS
            .iter()
            .filter(|c| {
                c.optional.is_some() && shown.iter().any(|key| key.as_str() == Some(c.key.id()))
            })
            .map(|c| c.key)
            .collect();
    }
    layout
}

/// What `save` writes: `{"widths":{…},"shown":[…]}`, whole numbers as integers.
pub fn layout_json(layout: &Layout) -> String {
    let mut widths = serde_json::Map::new();
    for column in &COLUMNS {
        if let Some(&width) = layout.widths.get(&column.key) {
            let value = if width.fract() == 0. {
                serde_json::Value::from(width as i64)
            } else {
                serde_json::Value::from(width as f64)
            };
            widths.insert(column.key.id().into(), value);
        }
    }
    let shown: Vec<&str> = layout.shown.iter().map(|key| key.id()).collect();
    serde_json::json!({ "widths": widths, "shown": shown }).to_string()
}

impl Layout {
    fn width_of(&self, column: &Column) -> Option<f32> {
        self.widths.get(&column.key).copied().or(column.width)
    }

    /// The track's floor: a flowing column has no width until it is resized.
    fn floor_of(&self, column: &Column) -> f32 {
        self.width_of(column)
            .unwrap_or(if column.key == ColumnKey::Path {
                PATH_MIN_WIDTH
            } else {
                HOST_MIN_WIDTH
            })
    }

    /// The columns drawn, in their order.
    pub fn visible(&self) -> Vec<&'static Column> {
        COLUMNS
            .iter()
            .filter(|c| c.optional.is_none() || self.shown.contains(&c.key))
            .collect()
    }

    /// `--flow-min-width`: every chosen column is always there, so a table too narrow
    /// for them scrolls sideways.
    pub fn min_width(&self, columns: &[&Column]) -> f32 {
        columns.iter().map(|c| self.floor_of(c)).sum::<f32>()
            + COLUMN_GAP * columns.len().saturating_sub(1) as f32
            + SIDE_PADDING * 2.
    }

    /// The tracks of `--flow-columns` resolved for a row `row_width` wide, as the grid
    /// sizes them: fixed tracks keep their width, `minmax(floor, fr)` tracks share what
    /// is left by their fractions (HOST 1, PATH 1.4), none below its floor.
    pub fn track_widths(&self, columns: &[&Column], row_width: f32) -> Vec<f32> {
        let available =
            row_width - SIDE_PADDING * 2. - COLUMN_GAP * columns.len().saturating_sub(1) as f32;
        let mut widths: Vec<Option<f32>> = columns.iter().map(|c| self.width_of(c)).collect();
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
                .filter(|&i| unit * fraction(columns[i]) < self.floor_of(columns[i]))
                .collect();
            if under.is_empty() {
                for i in flowing {
                    widths[i] = Some(unit * fraction(columns[i]));
                }
                break;
            }
            for i in under {
                widths[i] = Some(self.floor_of(columns[i]));
            }
        }
        widths.into_iter().map(|w| w.unwrap_or(0.)).collect()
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
fn tool_name(tag: FlowTag) -> &'static str {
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

/// The colour of each kind of rule that changes a flow: the bar and tint of a row it
/// touched, and its chip. An exposed port only carries the flow, so it has none and
/// marks nothing.
fn rule_color(tag: FlowTag, t: &Tokens) -> Option<Hsla> {
    match tag {
        FlowTag::Mock => Some(t.signal_fg),
        FlowTag::Redirect => Some(t.wire),
        FlowTag::Script => Some(t.script),
        FlowTag::Expose => None,
    }
}

/// The rule a row is marked for: the first that changed the flow.
fn marking_tag(flow: &FlowSummary, t: &Tokens) -> Option<FlowTag> {
    flow.tags
        .iter()
        .copied()
        .find(|tag| rule_color(*tag, t).is_some())
}

/// `Intl.NumberFormat('en-US')` for whole numbers.
fn exact_number(n: u64) -> String {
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

fn exact_bytes(bytes: u64) -> String {
    format!(
        "{} {}",
        exact_number(bytes),
        if bytes == 1 { "byte" } else { "bytes" }
    )
}

/// `FULL_DATE`: weekday, month, day and year, as en-US writes them.
fn full_date(epoch_ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(epoch_ms as i64)
        .map(|utc| {
            utc.with_timezone(&chrono::Local)
                .format("%a, %b %-d, %Y")
                .to_string()
        })
        .unwrap_or_default()
}

/// A cell's content and its tooltip: cells truncate, so each carries its exact value.
fn cell(
    key: ColumnKey,
    flow: &FlowSummary,
    rule: Option<Hsla>,
    t: &Tokens,
) -> (AnyElement, Option<String>) {
    let text = |value: String| div().truncate().child(value);
    let tip = |value: &str| (!value.is_empty()).then(|| value.to_string());
    match key {
        ColumnKey::Id => (
            text(flow.id.to_string())
                .text_color(t.faint)
                .into_any_element(),
            Some(flow.id.to_string()),
        ),
        ColumnKey::Rule => {
            // The rule the row is marked for comes first, so the chip's name and colour
            // agree.
            let marking = marking_tag(flow, t);
            let mut tags = flow.tags.clone();
            tags.sort_by_key(|tag| Some(*tag) != marking);
            let tools: Vec<&str> = tags.iter().map(|tag| tool_name(*tag)).collect();
            // The chip takes the row's rule colour, not the solid lime of Tag; outside a
            // marked row (a flow that only came through an exposed port) it is plain.
            let color = rule.unwrap_or(t.muted);
            let element = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .when_some(tools.first(), |this, first| {
                    this.child(
                        div()
                            .flex_none()
                            .rounded(px(3.))
                            .px(px(6.))
                            .py(px(1.))
                            .font_family(assets::MONO)
                            .text_size(px(10.))
                            .line_height(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color)
                            .bg(color.opacity(0.14))
                            .child(tracked(first, px(0.3))),
                    )
                })
                .when(tools.len() > 1, |this| {
                    this.child(
                        div()
                            .text_size(px(10.))
                            .text_color(t.faint)
                            .child(format!("+{}", tools.len() - 1)),
                    )
                })
                .into_any_element();
            (element, tip(&tools.join(", ")))
        }
        ColumnKey::Method => (
            text(flow.method.clone()).into_any_element(),
            tip(&flow.method),
        ),
        ColumnKey::Status => {
            if flow.state == FlowState::Failed {
                return (
                    div()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.err)
                        .child("ERR")
                        .into_any_element(),
                    flow.error.as_deref().and_then(tip),
                );
            }
            let look = crate::widgets::status_color::status_color(flow.status, t);
            (
                div()
                    .whitespace_nowrap()
                    .text_color(look.color)
                    .font_weight(look.weight)
                    .child(flow.status.map_or("…".to_string(), |s| s.to_string()))
                    .into_any_element(),
                flow.status.map(|s| s.to_string()),
            )
        }
        ColumnKey::Host => (text(flow.host.clone()).into_any_element(), tip(&flow.host)),
        ColumnKey::Path => {
            let failed = flow.state == FlowState::Failed;
            let title = match (&flow.error, failed) {
                (Some(error), true) if !error.is_empty() => format!("{}\n{error}", flow.url),
                _ => flow.url.clone(),
            };
            (
                text(flow.path.clone())
                    .text_color(if failed { t.err } else { t.fg })
                    .into_any_element(),
                tip(&title),
            )
        }
        ColumnKey::Client => (
            text(flow.client.clone()).into_any_element(),
            tip(&flow.client),
        ),
        ColumnKey::Type => {
            let kind = short_type(flow);
            let title = tip(&kind);
            (text(kind).into_any_element(), title)
        }
        ColumnKey::RequestSize => {
            let size = flow.request_size;
            (
                text(if size > 0 {
                    format_bytes(Some(size))
                } else {
                    String::new()
                })
                .text_right()
                .into_any_element(),
                (size > 0).then(|| exact_bytes(size)),
            )
        }
        ColumnKey::ResponseSize => (
            text(format_bytes(flow.response_size))
                .text_right()
                .into_any_element(),
            flow.response_size.map(exact_bytes),
        ),
        ColumnKey::DurationMs => (
            text(format_duration(flow.duration_ms))
                .text_right()
                .into_any_element(),
            flow.duration_ms
                .map(|ms| format!("{} ms", exact_number(ms))),
        ),
        ColumnKey::StartedAt => {
            let clock = format_clock_local(flow.started_at);
            let title = format!("{}, {clock}", full_date(flow.started_at));
            (text(clock).into_any_element(), Some(title))
        }
    }
}

/// The payload of a column edge being dragged.
struct ResizeColumn;

/// A drag draws nothing under the pointer.
struct NoGhost;

impl Render for NoGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// A resize in progress: the column, its width when it started, and where the pointer
/// was.
#[derive(Clone, Copy)]
struct Resizing {
    key: ColumnKey,
    from: f32,
    start_x: Pixels,
}

/// The effects' dependencies, compared with what they last ran for (the TSX's
/// `useEffect` deps).
#[derive(Clone, Copy, PartialEq)]
struct FollowDeps {
    last_id: Option<u64>,
    follow: bool,
    follows_tail: bool,
}

pub struct FlowTable {
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    ui: Entity<Ui>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    sort: Sort,
    layout: Layout,
    visible: VisibleFlows,
    /// The visible flows in the chosen order, and the sort they were put in.
    rows: Rc<Vec<u64>>,
    rows_sorted: Option<Sort>,
    /// Whether capture is shown: React mounts the table with it, and a remount starts
    /// again with arrival order, the top of the list and the effects run afresh.
    mounted: bool,
    /// The inspector layout the table was mounted under.
    mounted_layout: Option<DetailLayout>,
    follow_deps: Option<FollowDeps>,
    /// The focused id the scroll-into-view effect last ran for.
    seen_focus: Option<Option<u64>>,
    /// The width of the list as last laid out; the flowing columns share it.
    viewport_width: Pixels,
    resizing: Option<Resizing>,
    /// Each column edge can take the focus and be moved with the arrows.
    edge_focus: HashMap<ColumnKey, FocusHandle>,
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

impl FlowTable {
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
        let edge_focus = COLUMNS
            .iter()
            .map(|c| (c.key, cx.focus_handle().tab_index(0).tab_stop(true)))
            .collect();
        let mut table = Self {
            app,
            flows,
            ui,
            // The grid's `tabIndex={0}`.
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            sort: Sort::default(),
            layout: load_layout(read_stored(cx, LAYOUT_KEY).as_deref()),
            visible: VisibleFlows::default(),
            rows: Rc::default(),
            rows_sorted: None,
            mounted: false,
            mounted_layout: None,
            follow_deps: None,
            seen_focus: None,
            viewport_width: px(0.),
            resizing: None,
            edge_focus,
            menu: None,
            _subscriptions,
        };
        table.refresh(cx);
        table
    }

    /// How many flows pass the filters (`useVisibleFlows().length`).
    pub fn visible_len(&self) -> usize {
        self.visible.ids().len()
    }

    /// Brings the rows up to date and runs the effects of the TSX: follow new traffic,
    /// and bring a flow focused from elsewhere into view.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let (view, follow, layout) = {
            let ui = self.ui.read(cx);
            (ui.view, ui.follow, ui.detail_layout)
        };
        if view != View::Capture {
            if self.mounted {
                self.mounted = false;
                self.menu = None;
                self.resizing = None;
            }
            return;
        }
        // App.tsx keys the inspector's Splitter by the layout, so another layout mounts
        // the table afresh; closing the inspector does not.
        let remount = !self.mounted || self.mounted_layout != Some(layout);
        self.mounted_layout = Some(layout);
        if remount {
            self.mounted = true;
            self.sort = Sort::default();
            self.follow_deps = None;
            self.seen_focus = None;
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(0.)));
        }
        // `atBottom` is measured as the list was before the new rows (`onScroll`); a
        // new list starts there.
        let at_bottom = remount || self.at_bottom();

        let changed = {
            let flows = self.flows.read(cx);
            let ui = self.ui.read(cx);
            self.visible.refresh(flows, ui)
        };
        if changed || self.rows_sorted != Some(self.sort) {
            let flows = self.flows.read(cx);
            self.rows = Rc::new(sort_rows(self.visible.ids(), flows, self.sort));
            self.rows_sorted = Some(self.sort);
        }

        // Follow new traffic: always while follow is on, otherwise only while parked at
        // the bottom.
        let deps = FollowDeps {
            last_id: self.rows.last().copied(),
            follow,
            follows_tail: self.sort == Sort::default(),
        };
        if self.follow_deps != Some(deps) {
            self.follow_deps = Some(deps);
            if let (Some(last), true) = (deps.last_id, deps.follows_tail) {
                if follow {
                    self.ui
                        .update(cx, |ui, cx| ui.select([last], Some(last), cx));
                    self.scroll_to_end();
                } else if at_bottom {
                    self.scroll_to_end();
                }
            }
        }

        // A flow opened from elsewhere (a rule's last flows, a trace line) is brought
        // into view.
        let focused = self.ui.read(cx).focused_id;
        if self.seen_focus != Some(focused) {
            self.seen_focus = Some(focused);
            if let Some(index) = focused.and_then(|id| self.index_of(id)) {
                self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            }
        }
    }

    fn at_bottom(&self) -> bool {
        let state = self.scroll.0.borrow();
        let max = state.base_handle.max_offset().y;
        let top = -state.base_handle.offset().y;
        max - top < px(ROW_HEIGHT * 2.)
    }

    fn scroll_to_end(&self) {
        if !self.rows.is_empty() {
            self.scroll
                .scroll_to_item(self.rows.len() - 1, ScrollStrategy::Bottom);
        }
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|row| *row == id)
    }

    fn select(&self, ids: Vec<u64>, focused: Option<u64>, cx: &mut Context<Self>) {
        self.ui.update(cx, |ui, cx| ui.select(ids, focused, cx));
    }

    fn row_mouse_down(
        &mut self,
        id: u64,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let (focused, follow, mut selected) = {
            let ui = self.ui.read(cx);
            (ui.focused_id, ui.follow, ui.selected().to_vec())
        };
        let modifiers = event.modifiers;
        if modifiers.shift {
            if let Some(anchor) = focused {
                if let (Some(from), Some(to)) = (self.index_of(anchor), self.index_of(id)) {
                    let (lo, hi) = if from < to { (from, to) } else { (to, from) };
                    self.select(self.rows[lo..=hi].to_vec(), Some(anchor), cx);
                    return;
                }
            }
        }
        if modifiers.platform || modifiers.control {
            match selected.iter().position(|other| *other == id) {
                Some(at) => {
                    selected.remove(at);
                }
                None => selected.push(id),
            }
            self.select(selected, Some(id), cx);
            return;
        }
        if follow {
            self.ui.update(cx, |ui, cx| ui.set_follow(false, cx));
        }
        self.select(vec![id], Some(id), cx);
    }

    /// Removes the flows and clears the selection.
    fn remove(&self, ids: Vec<u64>, cx: &mut App) {
        remove_flows(&self.ui, ids, cx);
    }

    fn row_context_menu(
        &mut self,
        id: u64,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let Some(flow) = self.flows.read(cx).by_id.get(&id).cloned() else {
            return;
        };
        // On macOS gpui turns a Ctrl-click into a right click and drops Ctrl from the
        // event (and so from `window.modifiers()`). The web view saw both: the press
        // with Ctrl toggles the row, then the menu opens for the selection as it now
        // stands. Ctrl is still down, so the keyboard's state tells the two apart.
        if control_held() {
            let mut selected = self.ui.read(cx).selected().to_vec();
            match selected.iter().position(|other| *other == id) {
                Some(at) => {
                    selected.remove(at);
                }
                None => selected.push(id),
            }
            self.select(selected, Some(id), cx);
        }
        let (mut ids, pinned) = {
            let ui = self.ui.read(cx);
            (ui.selected().to_vec(), ui.pinned_hosts.contains(&flow.host))
        };
        if !ids.contains(&id) {
            ids = vec![id];
            self.select(ids.clone(), Some(id), cx);
        }

        let ui = self.ui.clone();
        let copy = move |text: String, what: &'static str, cx: &mut App| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            ui.update(cx, |ui, cx| ui.show_toast(format!("{what} copied"), cx));
        };
        let mut items: Vec<MenuItem> = Vec::new();
        {
            let copy = copy.clone();
            let url = flow.url.clone();
            items
                .push(MenuEntry::new("Copy URL", move |_, cx| copy(url.clone(), "URL", cx)).into());
        }
        {
            let copy = copy.clone();
            items.push(
                MenuEntry::new("Copy as cURL", move |_, cx| {
                    if let Some(detail) = bridge::host(cx).get_flow(id) {
                        copy(to_curl(&detail), "cURL command", cx);
                    }
                })
                .into(),
            );
        }
        {
            let copy = copy.clone();
            items.push(
                MenuEntry::new("Copy response body", move |_, cx| {
                    if let Some(detail) = bridge::host(cx).get_flow(id) {
                        let text = detail
                            .response_body
                            .and_then(|body| body.text)
                            .unwrap_or_default();
                        copy(text, "Response body", cx);
                    }
                })
                .disabled(flow.state != FlowState::Completed)
                .into(),
            );
        }
        // A diff needs exactly two flows, so the entries only appear then.
        if let [a, b] = ids[..] {
            items.push(MenuItem::Separator);
            for (label, part) in [
                ("Diff answers", ComparePart::Response),
                ("Diff requests", ComparePart::Request),
            ] {
                let ui = self.ui.clone();
                items.push(
                    MenuEntry::new(label, move |_, cx| diff_flows([a, b], part, &ui, cx)).into(),
                );
            }
        }
        items.push(MenuItem::Separator);
        let flow = Rc::new(flow);
        for (label, verb) in [
            ("Mock this answer…", FlowVerb::Mock),
            ("Redirect this host…", FlowVerb::Redirect),
            ("Change with a script…", FlowVerb::Script),
        ] {
            let (ui, flow) = (self.ui.clone(), flow.clone());
            items.push(
                MenuEntry::new(label, move |_, cx| run_flow_verb(verb, &flow, &ui, cx)).into(),
            );
        }
        items.push(MenuItem::Separator);
        {
            let ui = self.ui.clone();
            let host = flow.host.clone();
            let label = if pinned {
                format!("Unpin {host}")
            } else {
                format!("Pin {host}")
            };
            items.push(
                MenuEntry::new(label, move |_, cx| {
                    ui.update(cx, |ui, cx| ui.toggle_pinned(&host, cx))
                })
                .into(),
            );
        }
        {
            let ui = self.ui.clone();
            let label = if ids.len() > 1 {
                format!("Delete {} flows", ids.len())
            } else {
                "Delete".to_string()
            };
            items.push(
                MenuEntry::new(label, move |_, cx| remove_flows(&ui, ids.clone(), cx))
                    .danger()
                    .into(),
            );
        }
        self.open_menu(event.position, items, window, cx);
    }

    fn open_column_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let items = COLUMNS
            .iter()
            .filter_map(|c| {
                let name = c.optional?;
                let key = c.key;
                let this = this.clone();
                Some(
                    MenuEntry::new(name, move |_, cx| {
                        let _ = this.update(cx, |table, cx| table.toggle_column(key, cx));
                    })
                    .checked(self.layout.shown.contains(&key))
                    .toggle()
                    .into(),
                )
            })
            .collect();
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

    fn update_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.layout = layout;
        write_stored(cx, LAYOUT_KEY, &layout_json(&self.layout));
        cx.notify();
    }

    fn toggle_column(&mut self, key: ColumnKey, cx: &mut Context<Self>) {
        let mut layout = self.layout.clone();
        match layout.shown.iter().position(|k| *k == key) {
            Some(at) => {
                layout.shown.remove(at);
            }
            None => layout.shown.push(key),
        }
        self.update_layout(layout, cx);
    }

    /// Used by the keyboard: sets one column's width from the edge's current position.
    fn resize(&mut self, key: ColumnKey, width: f32, cx: &mut Context<Self>) {
        let mut layout = self.layout.clone();
        layout.widths.insert(key, clamp_width(width.round()));
        self.update_layout(layout, cx);
    }

    fn reset(&mut self, key: ColumnKey, cx: &mut Context<Self>) {
        let mut layout = self.layout.clone();
        layout.widths.remove(&key);
        self.update_layout(layout, cx);
    }

    fn end_resize(&mut self, cx: &mut Context<Self>) {
        if self.resizing.take().is_some() {
            write_stored(cx, LAYOUT_KEY, &layout_json(&self.layout));
            cx.notify();
        }
    }

    fn toggle_sort(&mut self, key: ColumnKey, cx: &mut Context<Self>) {
        self.sort = self.sort.toggled(key);
        self.refresh(cx);
        cx.notify();
    }

    fn move_selection(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let (focused, selected) = {
            let ui = self.ui.read(cx);
            (ui.focused_id, ui.selected().to_vec())
        };
        let current = focused.and_then(|id| self.index_of(id));
        let next = match current {
            None => 0,
            Some(at) if down => (at + 1).min(self.rows.len() - 1),
            Some(at) => at.saturating_sub(1),
        };
        let id = self.rows[next];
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

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(true, false, cx);
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(false, false, cx);
    }

    fn extend_next(&mut self, _: &ExtendNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(true, true, cx);
    }

    fn extend_previous(&mut self, _: &ExtendPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(false, true, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let focused = self.ui.read(cx).focused_id;
        self.select(self.rows.to_vec(), focused, cx);
    }

    fn remove_selected(&mut self, _: &RemoveSelected, _: &mut Window, cx: &mut Context<Self>) {
        let ids = self.ui.read(cx).selected().to_vec();
        self.remove(ids, cx);
    }

    /// Only here, with the table in focus: anywhere else a space is typing.
    fn toggle_pause(&mut self, _: &TogglePause, _: &mut Window, cx: &mut Context<Self>) {
        let capturing = self
            .app
            .read(cx)
            .status
            .as_ref()
            .map(|status| status.engine.capturing);
        if let Some(capturing) = capturing {
            self.app
                .update(cx, |app, cx| app.set_capturing(!capturing, cx));
        }
    }

    fn header(
        &self,
        columns: &[&'static Column],
        widths: &[f32],
        row_width: f32,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let scroll_x = {
            let handle = &self.scroll.0.borrow().base_handle;
            header_offset(handle.offset().x, handle.max_offset().x)
        };
        let tips = self.menu.is_none();
        let cells = columns
            .iter()
            .zip(widths)
            .enumerate()
            .map(|(index, (column, &width))| {
                let key = column.key;
                let sorted = self.sort.key == key;
                let chevron = match (sorted, key == ColumnKey::Id, self.sort.ascending) {
                    (true, false, true) => Some("chevron-up"),
                    (true, _, false) => Some("chevron-down"),
                    _ => None,
                };
                let edge = self.edge_focus[&key].clone();
                let label = column.label;
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .h_full()
                    .w(px(width))
                    .min_w_0()
                    // A `<button>`: a tab stop, before its column's edge.
                    .child(stop(
                        div()
                            .id(("flow-column", index))
                            .group(HEADER_GROUP)
                            .role(Role::ColumnHeader)
                            .aria_label(label)
                            .flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .items_center()
                            .gap(px(4.))
                            .when(column.right, |this| this.justify_end())
                            .when(sorted, |this| this.text_color(t.muted))
                            .hover(|s| s.text_color(t.fg))
                            .focus_visible(|s| s.shadow(focus_ring(t)))
                            // A click does not take the focus (WebKit's buttons).
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_sort(key, cx)))
                            .child(div().min_w_0().truncate().child(label.to_uppercase()))
                            .children(chevron.map(|name| {
                                icon(name, px(10.), t.muted)
                                    .group_hover(HEADER_GROUP, |s| s.text_color(t.fg))
                            })),
                    ))
                    .child(
                        // Reports the measured width: a flowing column has none stored.
                        reveal(
                            &edge,
                            div()
                                .id(("flow-column-edge", index))
                                .role(Role::Splitter)
                                .aria_label(format!("Resize the {label} column"))
                                .aria_orientation(Orientation::Vertical)
                                .aria_min_numeric_value(MIN_COLUMN_WIDTH as f64)
                                .aria_max_numeric_value(MAX_COLUMN_WIDTH as f64)
                                .aria_numeric_value(width.round() as f64)
                                .track_focus(&edge)
                                .absolute()
                                .top_0()
                                .h_full()
                                .w(px(8.))
                                .right(px(-8.))
                                .cursor_col_resize()
                                .hover(|s| s.bg(t.wire.opacity(0.5)))
                                .focus_visible(|s| s.bg(t.wire.opacity(0.5)))
                                .when(tips, |this| {
                                    this.tooltip(tooltip("Drag to resize, double-click to reset"))
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                        this.resizing = Some(Resizing {
                                            key,
                                            from: width,
                                            start_x: event.position.x,
                                        });
                                    }),
                                )
                                .on_drag(ResizeColumn, |_, _, _, cx| cx.new(|_| NoGhost))
                                .on_click(cx.listener(
                                    move |this, event: &gpui::ClickEvent, _, cx| {
                                        if event.click_count() == 2 {
                                            this.reset(key, cx);
                                        }
                                    },
                                ))
                                .on_key_down(cx.listener(
                                    move |this, event: &KeyDownEvent, _, cx| {
                                        let step = match event.keystroke.key.as_str() {
                                            "right" => 1.,
                                            "left" => -1.,
                                            _ => return,
                                        };
                                        cx.stop_propagation();
                                        let step = if event.keystroke.modifiers.shift {
                                            step * 10.
                                        } else {
                                            step
                                        };
                                        this.resize(key, width + step, cx);
                                    },
                                )),
                        ),
                    )
            });

        div()
            .id("flow-table-header")
            .flex()
            .flex_none()
            .overflow_hidden()
            .border_b_1()
            .border_color(t.line)
            .when(tips, |this| {
                this.tooltip(tooltip("Right-click to choose the columns"))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.open_column_menu(event, window, cx)
                }),
            )
            .child(
                div()
                    .id("flow-table-columns")
                    .role(Role::Row)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(COLUMN_GAP))
                    .px(px(SIDE_PADDING))
                    .h(px(HEADER_HEIGHT))
                    .w(px(row_width))
                    // The header is a separate element; its columns stay over the body's
                    // when that is scrolled sideways (see `header_offset`).
                    .ml(scroll_x)
                    .font_family(assets::MONO)
                    .text_size(px(10.))
                    .text_color(t.faint)
                    .children(cells),
            )
    }

    fn empty(&self, nothing_captured: bool, t: &Tokens, cx: &App) -> impl IntoElement {
        // `EmptyState`: `flex h-full items-center justify-center p-6 text-center
        // text-faint`.
        // The sentence is a block as wide as the table, so it wraps inside it: as a flex
        // item on its own, text keeps its full width and runs past the edges.
        let paragraph = div().w_full().min_w_0().text_center();
        div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .p(px(24.))
            .text_color(t.faint)
            .map(|this| {
                if !nothing_captured {
                    return this.child(
                        paragraph
                            .child("No flow matches. Pick another source, or relax the filters."),
                    );
                }
                let address = self
                    .app
                    .read(cx)
                    .status
                    .as_ref()
                    .map(|status| {
                        let ip = status
                            .engine
                            .addresses
                            .first()
                            .cloned()
                            .unwrap_or_else(|| "127.0.0.1".into());
                        format!("{ip}:{}", status.engine.port)
                    })
                    .unwrap_or_default();
                // One paragraph, so it wraps as the sentence it is; the address and the
                // verb are set in mono and muted (`font-mono text-muted`).
                let parts = [
                    ("Nothing captured yet. Point a device at ", false),
                    (address.as_str(), true),
                    (", or type ", false),
                    ("connect", true),
                    (".", false),
                ];
                let text: String = parts.iter().map(|(part, _)| *part).collect();
                let runs = parts
                    .iter()
                    .filter(|(part, _)| !part.is_empty())
                    .map(|(part, mono)| TextRun {
                        len: part.len(),
                        font: gpui::font(if *mono { assets::MONO } else { assets::SANS }),
                        color: if *mono { t.muted } else { t.faint },
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    })
                    .collect();
                this.child(paragraph.child(StyledText::new(text).with_runs(runs)))
            })
    }
}

/// Whether Ctrl is down right now, as the window server sees it.
#[cfg(target_os = "macos")]
pub(crate) fn control_held() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceFlagsState(state_id: i32) -> u64;
    }
    // kCGEventSourceStateCombinedSessionState, kCGEventFlagMaskControl.
    const COMBINED_SESSION_STATE: i32 = 0;
    const MASK_CONTROL: u64 = 1 << 18;
    // SAFETY: a plain query of the keyboard state, with no pointers involved.
    unsafe { CGEventSourceFlagsState(COMBINED_SESSION_STATE) & MASK_CONTROL != 0 }
}

/// Elsewhere a Ctrl-click stays a left click, which `row_mouse_down` handles.
#[cfg(not(target_os = "macos"))]
pub(crate) fn control_held() -> bool {
    false
}

/// `removeSelected`: nothing to do without ids; otherwise the flows go and so does the
/// selection.
fn remove_flows(ui: &Entity<Ui>, ids: Vec<u64>, cx: &mut App) {
    if ids.is_empty() {
        return;
    }
    bridge::host(cx).clear_flows(Some(ids));
    ui.update(cx, |ui, cx| ui.select([], None, cx));
}

/// One row (`FlowRow`).
#[allow(clippy::too_many_arguments)]
fn flow_row(
    flow: &FlowSummary,
    index: usize,
    selected: bool,
    columns: &[(ColumnKey, f32)],
    row_width: f32,
    t: &Tokens,
    tips: bool,
    table: WeakEntity<FlowTable>,
) -> impl IntoElement {
    // A flow a rule changed is marked in the colour of that rule's kind: a bar at the
    // left and a tint, and the Rule chip takes it. A selected row keeps the bar but not
    // the tint: selection has to read the same on every row.
    let rule = marking_tag(flow, t).and_then(|tag| rule_color(tag, t));
    let id = flow.id;
    let cells = columns.iter().enumerate().map(|(column, &(key, width))| {
        let (content, title) = cell(key, flow, rule, t);
        div()
            .id(column)
            .role(Role::Cell)
            .flex_none()
            .w(px(width))
            .min_w_0()
            .overflow_hidden()
            .when_some(title.filter(|_| tips), |this, title| {
                this.tooltip(tooltip(title))
            })
            .child(content)
    });
    let down = table.clone();
    div()
        .id(("flow-row", id))
        .role(Role::Row)
        .aria_row_index(index + 1)
        .aria_selected(selected)
        .relative()
        .flex()
        .items_center()
        .gap(px(COLUMN_GAP))
        .px(px(SIDE_PADDING))
        .h(px(ROW_HEIGHT))
        .w(px(row_width))
        .font_family(assets::MONO)
        .text_size(px(12.))
        .text_color(t.muted)
        .map(|this| match (selected, rule) {
            (true, _) => this.bg(t.select),
            (false, Some(rule)) => this
                .bg(rule.opacity(0.08))
                .hover(move |s| s.bg(rule.opacity(0.13))),
            (false, None) => this.hover(|s| s.bg(t.hover)),
        })
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let _ = down.update(cx, |table, cx| table.row_mouse_down(id, event, window, cx));
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            let _ = table.update(cx, |table, cx| {
                table.row_context_menu(id, event, window, cx)
            });
        })
        .when_some(rule, |this, rule| {
            this.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(2.))
                    .bg(rule),
            )
        })
        .children(cells)
}

impl Render for FlowTable {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let columns = self.layout.visible();
        let min_width = self.layout.min_width(&columns);
        let row_width = f32::from(self.viewport_width).max(min_width);
        let widths = self.layout.track_widths(&columns, row_width);
        let nothing_captured = self.flows.read(cx).order.is_empty();
        let rows = self.rows.clone();
        // While a menu is open, a tooltip that was on its way would land over it.
        let tips = self.menu.is_none();

        let header = self.header(&columns, &widths, row_width, &t, cx);

        let body = if rows.is_empty() {
            self.empty(nothing_captured, &t, cx).into_any_element()
        } else {
            let tracks: Rc<Vec<(ColumnKey, f32)>> = Rc::new(
                columns
                    .iter()
                    .zip(&widths)
                    .map(|(column, &width)| (column.key, width))
                    .collect(),
            );
            let flows = self.flows.clone();
            let ui = self.ui.clone();
            let table = cx.entity().downgrade();
            div()
                .relative()
                .size_full()
                .child(
                    uniform_list("flow-rows", rows.len(), move |range, _, cx| {
                        let t = cx.tokens().clone();
                        let flows = flows.read(cx);
                        let ui = ui.read(cx);
                        range
                            .filter_map(|index| {
                                let flow = flows.by_id.get(&rows[index])?;
                                Some(flow_row(
                                    flow,
                                    index,
                                    ui.is_selected(flow.id),
                                    &tracks,
                                    row_width,
                                    &t,
                                    tips,
                                    table.clone(),
                                ))
                            })
                            .collect()
                    })
                    .size_full()
                    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                    .track_scroll(&self.scroll),
                )
                // Sideways only when the chosen columns do not fit.
                .child(if min_width > f32::from(self.viewport_width) {
                    Scrollbar::new(&self.scroll)
                } else {
                    Scrollbar::vertical(&self.scroll)
                })
                .into_any_element()
        };

        let entity = cx.entity().downgrade();
        div()
            .debug_selector(|| "flow-table".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(t.bg)
            // The TSX sets the body's cursor for the whole drag.
            .when(self.resizing.is_some(), |this| this.cursor_col_resize())
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ResizeColumn>, _, cx| {
                    let Some(resizing) = this.resizing else {
                        return;
                    };
                    let width = clamp_width(
                        (resizing.from + f32::from(event.event.position.x - resizing.start_x))
                            .round(),
                    );
                    if this.layout.widths.get(&resizing.key) != Some(&width) {
                        this.layout.widths.insert(resizing.key, width);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_resize(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_resize(cx)),
            )
            .child(header)
            .child(reveal(
                &self.focus,
                div()
                    .id("flow-table")
                    .role(Role::Grid)
                    .aria_label("Flows")
                    .aria_row_count(self.rows.len())
                    .aria_column_count(columns.len())
                    .key_context(CONTEXT)
                    .track_focus(&self.focus)
                    .on_action(cx.listener(Self::toggle_pause))
                    .on_action(cx.listener(Self::remove_selected))
                    .on_action(cx.listener(Self::select_next))
                    .on_action(cx.listener(Self::select_previous))
                    .on_action(cx.listener(Self::extend_next))
                    .on_action(cx.listener(Self::extend_previous))
                    .on_action(cx.listener(Self::select_all))
                    .flex_1()
                    .min_h_0()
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
                    .on_prepaint(move |bounds, _, cx| {
                        let _ = entity.update(cx, |this, cx| {
                            if this.viewport_width != bounds.size.width {
                                this.viewport_width = bounds.size.width;
                                cx.notify();
                            }
                        });
                    })
                    .child(body),
            ))
            .children(self.menu.as_ref().map(|(menu, _)| menu.clone()))
    }
}

/// The header's sideways shift for the body's scroll offset. A wheel or trackpad event adds
/// its whole delta to the offset and asks for a draw; the body clamps the offset to its
/// edges during that draw, after the header was laid out, and asks for no second draw.
/// Clamping here the way the body does keeps the header over the columns when a scroll
/// runs past an edge, which momentum scrolling does at the end of most gestures.
fn header_offset(offset_x: Pixels, max_x: Pixels) -> Pixels {
    offset_x.clamp(-max_x.max(px(0.)), px(0.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reroute_core::flow::{FlowEvent, FlowSource};

    fn flow(id: u64, host: &str, status: Option<u16>, duration: Option<u64>) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: format!("http://{host}/{id}"),
            scheme: "http".into(),
            host: host.into(),
            path: format!("/{id}"),
            client: "curl".into(),
            client_addr: "127.0.0.1:1".into(),
            status,
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: duration,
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

    fn flows(list: Vec<FlowSummary>) -> Flows {
        let mut flows = Flows::default();
        flows.apply(vec![FlowEvent::Upsert { flows: list }]);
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
    fn the_header_follows_the_body_and_stops_at_its_edges() {
        // In range: the same shift as the body.
        assert_eq!(header_offset(px(-40.), px(300.)), px(-40.));
        // Past the right edge the body stops at its maximum, and so does the header.
        assert_eq!(header_offset(px(-350.), px(300.)), px(-300.));
        // Past the left edge the body stops at zero.
        assert_eq!(header_offset(px(25.), px(300.)), px(0.));
        // Nothing to scroll: never shifted, also before the body's first layout.
        assert_eq!(header_offset(px(-10.), px(0.)), px(0.));
    }

    #[test]
    fn a_header_click_turns_its_own_column_and_starts_another_ascending() {
        let sort = Sort::default().toggled(ColumnKey::Id);
        assert_eq!(
            sort,
            Sort {
                key: ColumnKey::Id,
                ascending: false
            }
        );
        assert_eq!(
            sort.toggled(ColumnKey::Host),
            Sort {
                key: ColumnKey::Host,
                ascending: true
            }
        );
    }

    #[test]
    fn the_stored_layout_is_read_as_load_layout_does() {
        let layout = load_layout(Some(
            r#"{"widths":{"host":10,"path":180.5,"method":"x","nope":3,"id":99999},"shown":["startedAt","host","client"]}"#,
        ));
        assert_eq!(layout.widths[&ColumnKey::Host], MIN_COLUMN_WIDTH);
        assert_eq!(layout.widths[&ColumnKey::Path], 180.5);
        assert_eq!(layout.widths[&ColumnKey::Id], MAX_COLUMN_WIDTH);
        assert!(!layout.widths.contains_key(&ColumnKey::Method));
        // Only optional columns, in the order they are drawn.
        assert_eq!(layout.shown, [ColumnKey::Client, ColumnKey::StartedAt]);
        assert_eq!(load_layout(Some("not json")), Layout::default());
        assert_eq!(load_layout(None), Layout::default());
    }

    #[test]
    fn the_layout_is_saved_with_the_keys_of_the_tsx() {
        let layout = Layout {
            widths: HashMap::from([(ColumnKey::Host, 140.), (ColumnKey::Path, 180.5)]),
            shown: vec![ColumnKey::RequestSize],
        };
        let saved = layout_json(&layout);
        let value: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(value["widths"]["host"], serde_json::json!(140));
        assert_eq!(value["widths"]["path"], serde_json::json!(180.5));
        assert_eq!(value["shown"], serde_json::json!(["requestSize"]));
        assert_eq!(load_layout(Some(&saved)), layout);
    }

    #[test]
    fn host_and_path_share_the_free_room_and_keep_their_floors() {
        let layout = Layout::default();
        let columns = layout.visible();
        let keys: Vec<_> = columns.iter().map(|c| c.key).collect();
        assert_eq!(
            keys,
            [
                ColumnKey::Id,
                ColumnKey::Method,
                ColumnKey::Status,
                ColumnKey::Host,
                ColumnKey::Path,
                ColumnKey::Rule,
                ColumnKey::Type,
                ColumnKey::ResponseSize,
                ColumnKey::DurationMs,
            ]
        );
        let fixed = 40. + 54. + 40. + 72. + 48. + 62. + 64.;
        let min = layout.min_width(&columns);
        assert_eq!(min, fixed + 120. + 200. + 8. * 8. + 28.);

        // Room to spare: the 800 left is shared 1 : 1.4.
        let widths = layout.track_widths(&columns, min + 480.);
        assert!((widths[3] - 800. / 2.4).abs() < 0.01);
        assert!((widths[4] - 800. * 1.4 / 2.4).abs() < 0.01);
        // Little room: PATH's share would be under its floor, so it holds the floor and
        // HOST takes the rest.
        let widths = layout.track_widths(&columns, min + 20.);
        assert_eq!(widths[4], 200.);
        assert!((widths[3] - 140.).abs() < 0.01);
        // Too narrow: both at their floors (the table scrolls sideways).
        let widths = layout.track_widths(&columns, min);
        assert_eq!((widths[3], widths[4]), (120., 200.));
    }

    #[test]
    fn a_resized_flowing_column_becomes_a_fixed_track() {
        let layout = Layout {
            widths: HashMap::from([(ColumnKey::Host, 150.)]),
            shown: vec![],
        };
        let columns = layout.visible();
        let min = layout.min_width(&columns);
        let widths = layout.track_widths(&columns, min + 100.);
        assert_eq!(widths[3], 150.);
        assert!((widths[4] - 300.).abs() < 0.01);
    }

    #[gpui::test]
    fn another_inspector_layout_mounts_the_table_afresh(cx: &mut gpui::TestAppContext) {
        use crate::model::ui::DetailLayout;
        use gpui::AppContext as _;
        let app = cx.new(|_| AppModel::default());
        let flows = cx.new(|_| flows(vec![flow(1, "b.test", None, None)]));
        let ui = cx.new(Ui::new);
        let table = cx.new(|cx| FlowTable::new(app, flows, ui.clone(), cx));
        let host = Sort {
            key: ColumnKey::Host,
            ascending: true,
        };
        table.update(cx, |table, cx| table.toggle_sort(ColumnKey::Host, cx));
        // Closing the inspector keeps the table where it is.
        ui.update(cx, |ui, cx| ui.close_detail(cx));
        cx.run_until_parked();
        assert_eq!(table.read_with(cx, |table, _| table.sort), host);
        ui.update(cx, |ui, cx| ui.set_detail_layout(DetailLayout::Bottom, cx));
        cx.run_until_parked();
        assert_eq!(table.read_with(cx, |table, _| table.sort), Sort::default());
    }

    /// Something in the table's key context that records which action came.
    struct Probe {
        focus: gpui::FocusHandle,
        fired: Vec<&'static str>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &SelectNext, _, _| this.fired.push("next")))
                .on_action(cx.listener(|this, _: &ExtendNext, _, _| this.fired.push("extend")))
                .on_action(cx.listener(|this, _: &SelectAll, _, _| this.fired.push("all")))
                .on_action(cx.listener(|this, _: &RemoveSelected, _, _| this.fired.push("remove")))
                .on_action(cx.listener(|this, _: &TogglePause, _, _| this.fired.push("pause")))
        }
    }

    #[gpui::test]
    fn the_keys_take_the_modifiers_the_tsx_ignores(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let bindings = bindings(cx);
            cx.bind_keys(bindings)
        });
        let window = cx.add_window(|_, cx| Probe {
            focus: cx.focus_handle(),
            fired: Vec::new(),
        });
        window
            .update(cx, |probe, window, cx| {
                window.focus(&probe.focus.clone(), cx)
            })
            .unwrap();
        for keys in [
            "down",
            "cmd-down",
            "alt-down",
            "shift-down",
            "cmd-shift-down",
            "cmd-a",
            "ctrl-a",
            "backspace",
            "shift-backspace",
            "alt-delete",
            "cmd-backspace",
            "ctrl-delete",
            "space",
            "shift-space",
            "alt-space",
            "cmd-space",
        ] {
            let keystroke = gpui::Keystroke::parse(keys).unwrap();
            cx.dispatch_keystroke(window.into(), keystroke);
        }
        cx.run_until_parked();
        let fired = window
            .read_with(cx, |probe, _| probe.fired.clone())
            .unwrap();
        assert_eq!(
            fired,
            [
                "next", "next", "next", "extend", "extend", "all", "all", "remove", "remove",
                "remove", "pause", "pause",
            ]
        );
    }

    #[test]
    fn numbers_and_dates_as_en_us_writes_them() {
        assert_eq!(exact_number(0), "0");
        assert_eq!(exact_number(999), "999");
        assert_eq!(exact_number(1234567), "1,234,567");
        assert_eq!(exact_bytes(1), "1 byte");
        assert_eq!(exact_bytes(2048), "2,048 bytes");
    }
}
