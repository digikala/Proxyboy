//! What `Inspector` of `crates/proxyboy-app/src/views/inspector/mod.rs` kept in its
//! fields: the flow shown and its detail, the tab and the parts chosen, the two panes'
//! find boxes, code views and table scrolls, the JSON tree. `views/inspector` reads and
//! changes it; it starts over when the inspector is not shown, or is shown in another
//! layout (the app keys the inspector by its layout and drops it when hidden).

use std::rc::Rc;

use ratatui::layout::Rect;

use proxyboy_core::flow::FlowState;
use proxyboy_core::FlowDetail;
use proxyboy_logic::filters::TextField;
use proxyboy_logic::format::BodyLanguage;

use super::ui::DetailLayout;
use super::InspectorTab;
use crate::views::code_view::CodeView;
use crate::widgets::field::{field, Field};
use crate::widgets::json_tree::JsonTree;
use crate::widgets::tabs::Tabs;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestPart {
    Headers,
    Query,
    Body,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponsePart {
    Headers,
    Body,
    Tree,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CookiePart {
    Sent,
    Set,
}

/// A part of a tab, as the row of parts offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Request(RequestPart),
    Response(ResponsePart),
    Cookies(CookiePart),
}

/// Which part of each tab is shown. Kept above the panes, so it stays as one flow follows
/// another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub request: RequestPart,
    pub response: ResponsePart,
    pub cookies: CookiePart,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            request: RequestPart::Headers,
            response: ResponsePart::Body,
            cookies: CookiePart::Sent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindMode {
    /// Matches can be stepped through (text views).
    Step,
    /// Matching rows are shown, there is nothing to step to (tables).
    Filter,
    /// The current view has no text to search (images, the tree, an empty body).
    None,
}

/// The two panes and their find boxes: everything but the answer is on the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Request,
    Response,
}

impl Pane {
    pub fn at(self) -> usize {
        match self {
            Pane::Request => 0,
            Pane::Response => 1,
        }
    }

    /// Full-text filter scopes whose text is copied into this pane's find box, so a flow
    /// found by a body search opens with the hit marked.
    pub fn seeded_by(self, field: TextField) -> bool {
        match self {
            Pane::Request => matches!(
                field,
                TextField::Any | TextField::RequestHeader | TextField::RequestBody
            ),
            Pane::Response => matches!(
                field,
                TextField::Any | TextField::ResponseHeader | TextField::ResponseBody
            ),
        }
    }
}

/// One pane's find box (`usePaneFind`).
#[derive(Clone, Debug)]
pub struct PaneFind {
    pub open: bool,
    pub field: Field,
    /// Match the user is on; counts freely up and down, the views wrap it.
    pub index: isize,
    /// The search text last copied in, so it is copied once per change.
    pub seed: String,
}

impl Default for PaneFind {
    fn default() -> Self {
        Self {
            open: false,
            field: field(""),
            index: 0,
            seed: String::new(),
        }
    }
}

impl PaneFind {
    pub fn query(&self) -> &str {
        self.field.text()
    }
}

/// The actions on the flow (`mock`, `redirect`, `script`, `diff with…`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Mock,
    Redirect,
    Script,
    Diff,
}

/// A control inside the inspector that Tab reaches before it leaves the inspector: the
/// app's tab stops (the close button, a banner's Open rule, the actions, the row of
/// tabs, the row of parts, the find box, and what the part shows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Close,
    Action(Act),
    OpenRule(usize),
    Tabs,
    Parts,
    Find,
    Content,
}

impl Stop {
    /// Inside a pane, where Ctrl+F is the pane's own find box.
    pub fn in_pane(self) -> bool {
        matches!(self, Stop::Tabs | Stop::Parts | Stop::Find | Stop::Content)
    }
}

/// What a click on the last frame's rectangle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Close,
    Action(Act),
    OpenRule(usize),
    /// A pane's row of tabs and its row of parts (the widgets tell the tab).
    Tabs(Pane),
    Parts(Pane),
    FindOpen(Pane),
    FindField(Pane),
    FindPrevious(Pane),
    FindNext(Pane),
    FindClose(Pane),
    Content(Pane),
    /// Anywhere else in a pane: it takes the keyboard.
    Pane(Pane),
}

/// What a tab shows in a pane, as `show` of the app works it out: how it is searched, the
/// find box's label and count, and the row of parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub mode: FindMode,
    /// What the find box searches, for its label.
    pub what: &'static str,
    pub count: usize,
    pub parts: Option<(Vec<(Part, String)>, Part)>,
    pub content: Content,
}

/// What fills a pane under its rows of tabs and parts.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// An empty state's sentence.
    Empty(String),
    /// A key-value table; `id` tells the tables apart for their scroll.
    Table {
        rows: Vec<proxyboy_core::flow::Header>,
        empty: &'static str,
    },
    /// The pane's code view, with the warning of a cut body above it.
    Code {
        truncated: bool,
    },
    Tree,
}

/// The text views of a flow, made once per flow and kept while it is shown.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    pub raw_request: Option<Rc<str>>,
    pub raw_response: Option<Rc<str>>,
    pub request_body: Option<(Rc<str>, BodyLanguage)>,
    pub response_body: Option<(Rc<str>, BodyLanguage)>,
}

#[derive(Clone, Debug)]
pub struct InspectorState {
    /// The layout it was made for; None while it is not shown.
    pub mounted: Option<DetailLayout>,
    /// The flow asked for and its summary's stamp (`state:status:responseSize`); the
    /// detail is loaded again when either changes.
    pub shown: Option<u64>,
    pub stamp: Option<(FlowState, Option<u16>, Option<u64>)>,
    /// While the next flow loads, the previous one stays, to avoid a flash of the empty
    /// state.
    pub detail: Option<Rc<FlowDetail>>,
    /// The flow whose detail is to be asked for, and the tick it was chosen on: the
    /// request goes with the next tick, so a key held over the table asks once.
    pub fetch: Option<(u64, u64)>,
    /// The flow whose detail was asked for and has not come yet.
    pub waiting: Option<u64>,
    pub texts: Texts,
    /// The tab shown in one column, and the left pane's tab when there are two.
    pub tab: InspectorTab,
    pub left_tab: InspectorTab,
    pub parts: Parts,
    pub finds: [PaneFind; 2],
    pub codes: [CodeView; 2],
    /// The first row of each pane's table, and the rows it had at the last draw.
    pub table_offsets: [usize; 2],
    pub table_heights: [usize; 2],
    pub tree: JsonTree,
    /// What each pane shows, worked out after every message (`prepare`).
    pub panes: [Option<Shown>; 2],
    pub searched: Option<TextField>,
    /// The control inside the inspector that has the keys while it has the focus.
    pub stop: Stop,
    /// The rows of tabs and parts as last drawn, per pane, for their clicks, with the
    /// first choice each shows (a narrow row starts late enough to show the chosen one).
    pub tab_rows: [Option<(Tabs, usize)>; 2],
    pub part_rows: [Option<(Tabs, usize)>; 2],
    /// The last frame's rectangles, in drawing order, and the whole area.
    pub hits: Vec<(Rect, Hit)>,
    pub area: Rect,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            mounted: None,
            shown: None,
            stamp: None,
            detail: None,
            fetch: None,
            waiting: None,
            texts: Texts::default(),
            tab: InspectorTab::Response,
            left_tab: InspectorTab::Request,
            parts: Parts::default(),
            finds: Default::default(),
            codes: Default::default(),
            table_offsets: [0; 2],
            table_heights: [0; 2],
            tree: JsonTree::default(),
            panes: [None, None],
            searched: None,
            stop: Stop::Content,
            tab_rows: [None, None],
            part_rows: [None, None],
            hits: Vec::new(),
            area: Rect::default(),
        }
    }
}

impl InspectorState {
    /// Beside the table (stacked, one pane) or below it (two panes).
    pub fn stacked(&self) -> bool {
        self.mounted != Some(DetailLayout::Bottom)
    }

    /// The pane whose find box is shown with `tab` in one column.
    pub fn pane_of(tab: InspectorTab) -> Pane {
        if tab == InspectorTab::Response {
            Pane::Response
        } else {
            Pane::Request
        }
    }

    /// The panes in view and the tab each shows.
    pub fn panes_in_view(&self) -> Vec<(Pane, InspectorTab)> {
        if self.detail.is_none() {
            Vec::new()
        } else if self.stacked() {
            vec![(Self::pane_of(self.tab), self.tab)]
        } else {
            vec![
                (Pane::Request, self.left_tab),
                (Pane::Response, InspectorTab::Response),
            ]
        }
    }

    pub fn hit_at(&self, at: ratatui::layout::Position) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(at))
            .map(|(_, hit)| *hit)
    }
}
