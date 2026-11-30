//! Diff's inputs and what the screen keeps about them. The store is the port of
//! `crates/proxyboy-app/src/screens/diff/model.rs` (`Compare`, `src/store/compare.ts`,
//! with `diffFlows` and the `diff` command); the rest is what the app's `DiffScreen` and
//! `DiffList` held in their fields (`screens/diff/mod.rs`, `list.rs`): each side parsed,
//! the comparison, the current difference, the unfolded runs, the side pickers, and the
//! terminal's own path field that stands in for the native file dialog.
//!
//! The store lives on `Model` for the whole run, as the app's global entity does, so the
//! sides survive leaving the screen.
//!
//! Typing in a text area (`widgets::editor`) waits 200 ms (`COMPARE_DELAY`, two ticks of
//! the loop) after it stops before both sides are compared again (`useDebounced`):
//! `typed` notes the text, `settle` on a later message runs the comparison. A whole step
//! (a load, a swap, a format, a clear) compares at once. Engine reads are answers
//! (`HostResult`), so a flow or file chosen for a side fills it when the answer comes.

use std::collections::{HashMap, HashSet};

use proxyboy_core::FlowDetail;
use proxyboy_logic::diff_parts::{
    build_items, flow_option, flow_source, has_json_body, origin_of, parse_side, ComparePart, Item,
    Parsed, Side, SideOrigin,
};
use proxyboy_logic::format::pretty_json;
use proxyboy_logic::json_diff::{diff_json, DiffOptions, JsonDiff};

use super::flows::Flows;
use super::ui::View;
use super::Model;
use crate::msg::HostRequest;
use crate::widgets::editor::Editor;
use crate::widgets::field::{field, Field};
use crate::widgets::select::{select, Select, SelectOption};

/// The side pickers list at most this many flows, newest first: a select of thousands is
/// no help.
pub const MAX_FLOW_OPTIONS: usize = 500;

pub const SIDES: [Side; 2] = [Side::Left, Side::Right];

/// Typing pauses this long before both sides are compared again: the app's 200 ms in
/// ticks of the loop.
pub const COMPARE_DELAY: u64 = 200 / super::TICK_MS;

pub fn at(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
    }
}

/// `left` / `right`, as the sentences say it.
pub fn word(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
    }
}

/// `Left` / `Right`, as the pickers' labels say it.
pub fn name(side: Side) -> &'static str {
    match side {
        Side::Left => "Left",
        Side::Right => "Right",
    }
}

fn part_noun(part: ComparePart) -> &'static str {
    match part {
        ComparePart::Response => "answer",
        ComparePart::Request => "request",
    }
}

/// The controls of the screen that take the focus, besides the card (`ScreenPart::Diff`:
/// the list of differences, or the left text area while the text areas are shown). In
/// the order of the page, which is the Tab order (`views/tab_order.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffStop {
    Picker(Side),
    /// Answers or Requests.
    Part,
    /// "Paste JSON…" / "Show differences".
    Editing,
    SortKeys,
    ShowUnchanged,
    Open(Side),
    Format(Side),
    Clear(Side),
    Swap,
    /// The path field "Open file" opens, in place of the native file dialog.
    Path,
    RightEditor,
    Previous,
    Next,
    CopyPath,
}

/// A side as it is loaded: its text and where it came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompareSide {
    pub text: String,
    /// "Response #12 · GET https://…" for a flow (the top bar reads the id from it), a
    /// file's path, or empty for typed or pasted text.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LoadedSide {
    pub text: String,
    pub source: String,
    /// The text as loaded from its source, to tell when it has been edited since.
    pub original: String,
    pub origin: SideOrigin,
}

impl LoadedSide {
    fn empty() -> Self {
        Self {
            text: String::new(),
            source: String::new(),
            original: String::new(),
            origin: SideOrigin::Pasted,
        }
    }

    fn loaded(side: CompareSide) -> Self {
        Self {
            origin: origin_of(&side.source),
            original: side.text.clone(),
            text: side.text,
            source: side.source,
        }
    }

    /// The part of the flows a newly loaded side says it holds, if it comes from one.
    fn part_or(&self, fallback: ComparePart) -> ComparePart {
        match self.origin {
            SideOrigin::Flow { part, .. } => part,
            _ => fallback,
        }
    }
}

/// Two flows asked for at once (`diffFlows`): the answers wait here until both came.
#[derive(Clone, Debug)]
pub struct PairLoad {
    pub ids: [u64; 2],
    pub part: ComparePart,
    pub got: [Option<Option<Box<FlowDetail>>>; 2],
}

/// The path field of one side, open after "Open file".
#[derive(Clone, Debug)]
pub struct PathField {
    pub side: Side,
    pub field: Field,
    /// What Tab found when it could not settle on one name.
    pub candidates: Vec<String>,
}

pub struct Compare {
    pub left: LoadedSide,
    pub right: LoadedSide,
    /// Which body of the flows the sides that come from flows hold.
    pub part: ComparePart,
    pub sort_keys: bool,
    pub show_unchanged: bool,
    /// The two text areas are shown instead of the differences.
    pub editing: bool,

    pub parsed: [Parsed; 2],
    pub diff: Option<JsonDiff>,
    /// The difference the bar under the card shows; the first from the start.
    pub current: usize,
    /// Unfolded runs, by the row they start at (`DiffList::expanded`).
    pub expanded: HashSet<usize>,
    /// What the list shows: rows and folds.
    pub items: Vec<Item>,
    pub item_of_row: HashMap<usize, usize>,
    /// The first item the list shows, and how many it showed at the last draw.
    pub offset: usize,
    pub list_rows: usize,
    /// Where the list was drawn, for the mouse.
    pub list_area: ratatui::layout::Rect,
    /// How far each text area is scrolled, in lines.
    pub editor_scroll: [u16; 2],

    pub pickers: [Select; 2],
    /// The flows the pickers offer, for the flows' version and the part they were made for.
    flow_options: Option<(u64, ComparePart, Vec<SelectOption>)>,
    /// A flow asked for to fill a side, by side.
    pub pending: [Option<(u64, ComparePart)>; 2],
    pub pending_pair: Option<PairLoad>,
    /// A file asked for to fill a side.
    pub pending_file: Option<(Side, String)>,
    pub path: Option<PathField>,

    /// The two text areas, and the side's text each was last given, so a whole step
    /// reaches it and its own edits are not given back to it.
    pub editors: [Editor; 2],
    pub shown: [String; 2],
    /// The texts the comparison was made of.
    pub compared: [String; 2],
    /// The tick at which typed text is compared, per side.
    pub settle_at: [Option<u64>; 2],
    /// The differences are marked in the side's text area for the comparison as it is.
    pub marked: [bool; 2],
}

impl Default for Compare {
    fn default() -> Self {
        let mut compare = Self {
            left: LoadedSide::empty(),
            right: LoadedSide::empty(),
            part: ComparePart::Response,
            sort_keys: false,
            show_unchanged: false,
            editing: false,
            parsed: [Parsed::Empty, Parsed::Empty],
            diff: None,
            current: 0,
            expanded: HashSet::new(),
            items: Vec::new(),
            item_of_row: HashMap::new(),
            offset: 0,
            list_rows: 0,
            list_area: ratatui::layout::Rect::default(),
            editor_scroll: [0, 0],
            pickers: [
                select(Vec::new(), "").label("Left"),
                select(Vec::new(), "").label("Right"),
            ],
            flow_options: None,
            pending: [None, None],
            pending_pair: None,
            pending_file: None,
            path: None,
            editors: [Editor::new(""), Editor::new("")],
            shown: [String::new(), String::new()],
            compared: [String::new(), String::new()],
            settle_at: [None, None],
            marked: [false, false],
        };
        compare.compute();
        compare
    }
}

impl Compare {
    pub fn side(&self, side: Side) -> &LoadedSide {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn side_mut(&mut self, side: Side) -> &mut LoadedSide {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    // ------------------------------------------------------------ the store

    #[must_use]
    pub fn set_text(&mut self, side: Side, text: String) -> bool {
        if self.side(side).text == text {
            return false;
        }
        self.side_mut(side).text = text;
        self.editor_scroll[at(side)] = 0;
        self.compute();
        true
    }

    #[must_use]
    pub fn load(&mut self, side: Side, value: CompareSide) -> bool {
        let next = LoadedSide::loaded(value);
        self.part = next.part_or(self.part);
        *self.side_mut(side) = next;
        self.editor_scroll[at(side)] = 0;
        self.compute();
        true
    }

    #[must_use]
    pub fn load_both(&mut self, left: CompareSide, right: CompareSide) -> bool {
        let left = LoadedSide::loaded(left);
        let right = LoadedSide::loaded(right);
        self.part = left.part_or(right.part_or(self.part));
        self.left = left;
        self.right = right;
        // Two flows chosen from capture come with their own differences to look at.
        self.editing = false;
        self.editor_scroll = [0, 0];
        self.compute();
        true
    }

    /// Keeps the side's text but no longer ties it to a flow or file.
    #[must_use]
    pub fn detach(&mut self, side: Side) -> bool {
        let side = self.side_mut(side);
        side.source.clear();
        side.origin = SideOrigin::Pasted;
        true
    }

    #[must_use]
    pub fn swap(&mut self) -> bool {
        std::mem::swap(&mut self.left, &mut self.right);
        self.editor_scroll.swap(0, 1);
        self.compute();
        true
    }

    #[must_use]
    pub fn set_sort_keys(&mut self, sort_keys: bool) -> bool {
        if self.sort_keys == sort_keys {
            return false;
        }
        self.sort_keys = sort_keys;
        self.compute();
        true
    }

    #[must_use]
    pub fn set_show_unchanged(&mut self, show_unchanged: bool) -> bool {
        if self.show_unchanged == show_unchanged {
            return false;
        }
        self.show_unchanged = show_unchanged;
        self.rebuild();
        self.scroll_to(self.current);
        true
    }

    #[must_use]
    pub fn set_editing(&mut self, editing: bool) -> bool {
        if self.editing == editing {
            return false;
        }
        self.editing = editing;
        self.marked = [false, false];
        true
    }

    /// A side's text as its text area has it after an edit: compared once typing has
    /// paused for `COMPARE_DELAY` (`settle_later`).
    pub fn typed(&mut self, side: Side, text: String, now: u64) {
        self.shown[at(side)] = text.clone();
        self.side_mut(side).text = text;
        self.marked[at(side)] = false;
        self.settle_at[at(side)] = Some(now + COMPARE_DELAY);
    }

    /// Compares the typed texts once their pause is over. True when it ran.
    #[must_use]
    pub fn settle(&mut self, now: u64) -> bool {
        if !self.settle_at.iter().flatten().any(|at| *at <= now) {
            return false;
        }
        if self.compared == [self.left.text.clone(), self.right.text.clone()] {
            self.settle_at = [None, None];
            return false;
        }
        self.compute();
        true
    }

    // ------------------------------------------------------------ the comparison

    /// Both sides parsed and compared (`DiffScreen::compute`). A new comparison starts at
    /// its first difference, its folds closed and its list at the top.
    fn compute(&mut self) {
        self.settle_at = [None, None];
        self.marked = [false, false];
        self.compared = [self.left.text.clone(), self.right.text.clone()];
        self.parsed = [parse_side(&self.left.text), parse_side(&self.right.text)];
        self.diff = match &self.parsed {
            [Parsed::Ok(left), Parsed::Ok(right)] => Some(diff_json(
                left,
                right,
                DiffOptions {
                    sort_keys: self.sort_keys,
                },
            )),
            _ => None,
        };
        self.current = 0;
        self.expanded.clear();
        self.offset = 0;
        self.rebuild();
    }

    /// `DiffList::rebuild`.
    fn rebuild(&mut self) {
        let Some(diff) = &self.diff else {
            self.items.clear();
            self.item_of_row.clear();
            return;
        };
        self.items = build_items(&diff.rows, &self.expanded, self.show_unchanged);
        self.item_of_row = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                Item::Row { row } => Some((*row, index)),
                Item::Fold { .. } => None,
            })
            .collect();
        self.offset = self.offset.min(self.max_offset());
    }

    pub fn total(&self) -> usize {
        self.diff.as_ref().map_or(0, |diff| diff.differences.len())
    }

    /// Whether ↑ and ↓ are the screen's: differences shown, and no text areas.
    pub fn keys_active(&self) -> bool {
        self.total() > 0 && !self.editing
    }

    /// Steps to a difference, round the ends, and brings it into view (`DiffScreen::go`).
    #[must_use]
    pub fn go(&mut self, index: isize) -> bool {
        let total = self.total();
        if total == 0 {
            return false;
        }
        self.current = index.rem_euclid(total as isize) as usize;
        self.scroll_to(self.current);
        true
    }

    /// A row of this difference was clicked (`DiffListEvent::Pick`).
    #[must_use]
    pub fn pick(&mut self, difference: usize) -> bool {
        if difference >= self.total() || difference == self.current {
            return false;
        }
        self.current = difference;
        true
    }

    /// Unfolds the run that starts at `from`.
    #[must_use]
    pub fn unfold(&mut self, from: usize) -> bool {
        if !self.expanded.insert(from) {
            return false;
        }
        self.rebuild();
        true
    }

    fn max_offset(&self) -> usize {
        self.items.len().saturating_sub(self.list_rows.max(1))
    }

    /// Brings a difference to the middle of the list (`ScrollStrategy::Center`).
    fn scroll_to(&mut self, difference: usize) {
        let row = self
            .diff
            .as_ref()
            .and_then(|diff| diff.differences.get(difference))
            .map(|d| d.row);
        let Some(&index) = row.and_then(|row| self.item_of_row.get(&row)) else {
            return;
        };
        let rows = self.list_rows.max(1);
        self.offset = index.saturating_sub(rows / 2).min(self.max_offset());
    }

    /// Scrolls the list by `by` items, within its ends.
    #[must_use]
    pub fn scroll(&mut self, by: isize) -> bool {
        let next = (self.offset as isize + by).clamp(0, self.max_offset() as isize) as usize;
        let moved = next != self.offset;
        self.offset = next;
        moved
    }

    /// The list told how many rows it has, at a draw.
    pub fn set_list_rows(&mut self, rows: usize) {
        if rows != self.list_rows {
            self.list_rows = rows;
            self.offset = self.offset.min(self.max_offset());
        }
    }

    // ------------------------------------------------------------ the pickers

    /// The pickers list the flows with a JSON body of the part, the side's own source, and
    /// "Pasted text" (`DiffScreen::sync_pickers`). Only what changed is set, so an open list
    /// keeps its place.
    pub fn sync_pickers(&mut self, flows: &Flows) {
        let fresh =
            matches!(&self.flow_options, Some((v, p, _)) if *v == flows.version && *p == self.part);
        if !fresh {
            let options = flows
                .order
                .iter()
                .rev()
                .filter_map(|id| flows.by_id.get(id))
                .filter(|flow| has_json_body(flow, self.part))
                .take(MAX_FLOW_OPTIONS)
                .map(|flow| SelectOption::new(format!("flow:{}", flow.id), flow_option(flow)))
                .collect();
            self.flow_options = Some((flows.version, self.part, options));
        }
        let listed: &[SelectOption] = self
            .flow_options
            .as_ref()
            .map_or(&[], |(_, _, options)| options.as_slice());
        for side in SIDES {
            let state = self.side(side);
            let value = picker_value(&state.origin);
            let mut options = vec![SelectOption::new(
                "pasted",
                if state.origin == SideOrigin::Pasted && state.text.trim().is_empty() {
                    "Pick a flow, paste JSON or open a file"
                } else {
                    "Pasted text"
                },
            )];
            if let SideOrigin::File { path } = &state.origin {
                options.push(SelectOption::new("file", format!("File · {path}")));
            }
            // The side's own flow stays listed when it has left the list (dropped, or no
            // JSON body of this kind).
            if let SideOrigin::Flow { id, .. } = &state.origin {
                if !listed.iter().any(|option| option.value == value) {
                    let label = match flows.by_id.get(id) {
                        Some(flow) => flow_option(flow),
                        None => format!("#{id} · no longer captured"),
                    };
                    options.push(SelectOption::new(value.clone(), label));
                }
            }
            options.extend(listed.iter().cloned());
            let picker = &mut self.pickers[at(side)];
            if picker.options != options {
                picker.options = options;
                picker.open = false;
            }
            let selected = picker.options.iter().position(|o| o.value == value);
            if picker.selected != selected {
                picker.selected = selected;
                if !picker.open {
                    picker.highlighted = selected.unwrap_or(0);
                }
            }
        }
    }

    // ------------------------------------------------------------ the path field

    #[must_use]
    pub fn open_path(&mut self, side: Side) -> bool {
        let start = match &self.side(side).origin {
            SideOrigin::File { path } => path.clone(),
            _ => String::new(),
        };
        self.path = Some(PathField {
            side,
            field: field("")
                .placeholder(format!("Open a file on the {} side", word(side)))
                .value(start)
                .focused(true),
            candidates: Vec::new(),
        });
        true
    }

    #[must_use]
    pub fn close_path(&mut self) -> bool {
        self.path.take().is_some()
    }
}

/// The picker's value for a side's origin.
fn picker_value(origin: &SideOrigin) -> String {
    match origin {
        SideOrigin::Flow { id, .. } => format!("flow:{id}"),
        SideOrigin::File { .. } => "file".into(),
        SideOrigin::Pasted => "pasted".into(),
    }
}

/// The body of a flow as a side's text, and its source (`diffSide`). None when the flow
/// has no body of that part to compare.
fn side_of(detail: &FlowDetail, part: ComparePart) -> Option<CompareSide> {
    let body = match part {
        ComparePart::Request => detail.request_body.as_ref(),
        ComparePart::Response => detail.response_body.as_ref(),
    };
    let text = body.and_then(|body| body.text.as_deref()).unwrap_or("");
    (!text.trim().is_empty()).then(|| CompareSide {
        text: pretty_json(text),
        source: flow_source(
            part,
            detail.summary.id,
            &detail.summary.method,
            &detail.summary.url,
        ),
    })
}

/// `diffSide` as `load_both` takes it: an empty body loads as an empty side.
fn side_or_empty(detail: &FlowDetail, part: ComparePart) -> CompareSide {
    side_of(detail, part).unwrap_or_else(|| CompareSide {
        text: String::new(),
        source: flow_source(
            part,
            detail.summary.id,
            &detail.summary.method,
            &detail.summary.url,
        ),
    })
}

impl Model {
    /// Fills a side with one body of a captured flow (`DiffScreen::load_flow`), once the
    /// host answers.
    pub fn diff_load_flow(&mut self, side: Side, id: u64, part: ComparePart) {
        self.compare.pending[at(side)] = Some((id, part));
        self.requests.push(HostRequest::GetFlow(id));
    }

    /// Opens Diff with the bodies of two flows side by side, the older one on the left
    /// (`diffFlows`). The view changes once both are read, as the app's does after its
    /// reads.
    pub fn diff_flows(&mut self, ids: [u64; 2], part: ComparePart) {
        let ids = [ids[0].min(ids[1]), ids[0].max(ids[1])];
        self.compare.pending_pair = Some(PairLoad {
            ids,
            part,
            got: [None, None],
        });
        self.requests.push(HostRequest::GetFlow(ids[0]));
        if ids[1] != ids[0] {
            self.requests.push(HostRequest::GetFlow(ids[1]));
        }
    }

    /// The `diff` command (`diff_command` of the app): two flows by id, else the two
    /// selected, else Diff as it is. Whether the flows are there is the list's say.
    pub fn diff_command(&mut self, a: Option<u64>, b: Option<u64>) {
        if let (Some(a), Some(b)) = (a, b) {
            let missing: Vec<u64> = [a, b]
                .into_iter()
                .filter(|id| !self.flows.by_id.contains_key(id))
                .collect();
            if !missing.is_empty() {
                let message = if missing.len() == 2 {
                    format!("No flows #{a} and #{b}")
                } else {
                    format!("No flow #{}", missing[0])
                };
                return self.toast(message);
            }
            return self.diff_flows([a, b], ComparePart::Response);
        }
        if let [a, b] = self.ui.selected() {
            let ids = [*a, *b];
            return self.diff_flows(ids, ComparePart::Response);
        }
        self.dirty |= self.ui.set_view(View::Diff);
    }

    /// Answers or Requests: sides that came from flows are filled again with the other
    /// body (`DiffScreen::switch_part`).
    pub fn diff_switch_part(&mut self, part: ComparePart) {
        self.compare.part = part;
        self.dirty = true;
        for side in SIDES {
            if let SideOrigin::Flow { id, part: had } = self.compare.side(side).origin {
                if had != part {
                    self.diff_load_flow(side, id, part);
                }
            }
        }
    }

    /// Reads a file into a side (`DiffScreen::open_file`, after the dialog).
    pub fn diff_open_file(&mut self, side: Side, path: String) {
        self.compare.pending_file = Some((side, path.clone()));
        self.requests.push(HostRequest::ReadTextFile(path));
    }

    /// `getFlow` answered: a side waiting for it is filled, or a pair is complete.
    pub fn diff_flow_answer(&mut self, id: u64, detail: Option<&FlowDetail>) {
        for side in SIDES {
            let Some((wanted, part)) = self.compare.pending[at(side)] else {
                continue;
            };
            if wanted != id {
                continue;
            }
            self.compare.pending[at(side)] = None;
            let Some(detail) = detail else {
                self.toast(format!("Flow #{id} is no longer captured"));
                continue;
            };
            match side_of(detail, part) {
                Some(value) => self.dirty |= self.compare.load(side, value),
                None => self.toast(format!("Flow #{id} has no {} body", part_noun(part))),
            }
        }

        let Some(pair) = self.compare.pending_pair.as_mut() else {
            return;
        };
        for (i, wanted) in pair.ids.into_iter().enumerate() {
            if wanted == id && pair.got[i].is_none() {
                pair.got[i] = Some(detail.map(|d| Box::new(d.clone())));
            }
        }
        if pair.got.iter().any(Option::is_none) {
            return;
        }
        let Some(pair) = self.compare.pending_pair.take() else {
            return;
        };
        let [first, second] = pair.ids;
        let [a, b] = pair.got.map(Option::flatten);
        match (a, b) {
            (Some(a), Some(b)) => {
                let (left, right) = (side_or_empty(&a, pair.part), side_or_empty(&b, pair.part));
                self.dirty |= self.compare.load_both(left, right);
                self.dirty |= self.ui.set_view(View::Diff);
            }
            (None, None) => self.toast("These flows are no longer captured"),
            (a, _) => {
                let gone = if a.is_some() { second } else { first };
                self.toast(format!("Flow #{gone} is no longer captured"));
            }
        }
    }

    /// `readTextFile` answered: the side waiting for this path takes the text, pretty
    /// printed, with the path as its source; an error is the toast.
    pub fn diff_file_answer(&mut self, path: &str, result: Result<String, String>) {
        let Some((side, wanted)) = self.compare.pending_file.clone() else {
            return;
        };
        if wanted != path {
            return;
        }
        self.compare.pending_file = None;
        match result {
            Ok(text) => {
                let value = CompareSide {
                    text: pretty_json(&text),
                    source: path.to_string(),
                };
                self.dirty |= self.compare.load(side, value);
            }
            Err(error) => self.toast(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(text: &str, source: &str) -> CompareSide {
        CompareSide {
            text: text.into(),
            source: source.into(),
        }
    }

    #[test]
    fn loading_a_flow_side_takes_its_part() {
        let mut c = Compare::default();
        let _ = c.load(Side::Right, side("{}", "Request #4 · POST https://a.test/"));
        assert_eq!(c.part, ComparePart::Request);
        assert_eq!(
            c.right.origin,
            SideOrigin::Flow {
                id: 4,
                part: ComparePart::Request
            }
        );
        assert_eq!(c.right.original, "{}");
        // A file keeps the part.
        let _ = c.load(Side::Left, side("[]", "/tmp/a.json"));
        assert_eq!(c.part, ComparePart::Request);
        assert_eq!(c.total(), 1);
    }

    #[test]
    fn two_flows_leave_editing_and_take_the_left_part() {
        let mut c = Compare::default();
        let _ = c.set_editing(true);
        let _ = c.load_both(
            side("1", "Response #1 · GET https://a.test/"),
            side("2", "Request #2 · GET https://a.test/"),
        );
        assert!(!c.editing);
        assert_eq!(c.part, ComparePart::Response);
    }

    #[test]
    fn detach_keeps_the_text_and_swap_trades_sides() {
        let mut c = Compare::default();
        let _ = c.load(Side::Left, side("{\"a\":1}", "/tmp/a.json"));
        let _ = c.set_text(Side::Left, "{\"a\":2}".into());
        let _ = c.detach(Side::Left);
        assert_eq!(c.left.text, "{\"a\":2}");
        assert_eq!(c.left.source, "");
        assert_eq!(c.left.origin, SideOrigin::Pasted);
        let _ = c.swap();
        assert_eq!(c.right.text, "{\"a\":2}");
        assert_eq!(c.left.text, "");
    }

    #[test]
    fn stepping_wraps_round_the_ends_and_a_new_comparison_starts_over() {
        let mut c = Compare::default();
        let _ = c.set_text(Side::Left, r#"{"a":1,"b":2,"c":3}"#.into());
        let _ = c.set_text(Side::Right, r#"{"a":2,"b":3,"c":4}"#.into());
        assert_eq!(c.total(), 3);
        assert!(c.go(-1));
        assert_eq!(c.current, 2);
        assert!(c.go(3));
        assert_eq!(c.current, 0);
        let _ = c.go(1);
        let _ = c.set_sort_keys(true);
        assert_eq!(c.current, 0);
    }
}
