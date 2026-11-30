//! `RedirectScreen` of `crates/proxyboy-app/src/screens/redirect/mod.rs`
//! (RedirectScreen.tsx): the Redirects tool's own panel inside the rule screen of
//! `screens::rules`. Matching requests go to another scheme, host, port, path or query.
//! The panel is "Send it to" (`send_it_to.rs`) and "Try it on a captured flow"
//! (`try_it.rs`); the matcher, the list, the title, Save and the rail of the flows last
//! sent elsewhere are the scaffold's, set up by `specs::REDIRECT`.
//!
//! The panel plugs into the scaffold through `specs::ToolPanel` (`PANEL`). Its state is
//! `RuleEditor::redirect`, made and dropped with the editor, as the app's entities are
//! with the screen.
//!
//! What differs from the app, and why:
//! - The parts' tooltips (`http or https`, …) show in the status bar while their field
//!   has the focus (`hint`), there being no hover.
//! - "Arrives as" shows `-` for a part the match does not fix (the app's `—` is outside
//!   the glyphs of ARCHITECTURE.md D7).
//! - A set part shows its text in signal rather than its field's border; the fields are
//!   one row without a border.
//! - The address asked and the address sent are clipped with `…`, not wrapped (D7).

mod send_it_to;
mod try_it;

#[cfg(test)]
mod tests;

use crossterm::event::{Event, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::Frame;

use proxyboy_core::rules::RedirectRule;

use super::rules::editor::Env;
use super::rules::specs::ToolPanel;
use crate::model::frame::Target;
use crate::model::rules::{RuleEditor, RuleHit, RuleStop, Shown};
use crate::model::{Focus, Model, ScreenPart};
use crate::msg::HostResult;
use crate::theme::Theme;
use crate::widgets::field::{field, Field};
use crate::widgets::select::{select, Select};

pub use try_it::Preview;

/// The controls of the panel, in Tab order: the five parts' fields, the Host-header box,
/// the captured flow's picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedirectStop {
    Scheme,
    Host,
    Port,
    Path,
    Query,
    PreserveHost,
    Picker,
}

/// What the panel keeps while Redirects is shown.
#[derive(Debug)]
pub struct RedirectPanel {
    /// One field per part, in the order of `PARTS`.
    pub fields: [Field; 5],
    /// Whether the host field had the focus at the last sync: leaving it splits a URL.
    pub on_host: bool,
    /// The flows captured when the counts were last taken, and the counts' generation
    /// they are of.
    pub taken: (u64, Vec<u64>),
    /// The matching flows on offer, newest first, and the generation and matcher they
    /// are of.
    pub offered: Vec<proxyboy_core::FlowSummary>,
    pub offered_for: Option<(u64, proxyboy_core::rules::matcher::Matcher)>,
    /// The flow picked; shown while it still matches.
    pub chosen: Option<u64>,
    pub picker: Select,
    /// The engine's last answer and the address it answers for.
    pub preview: Option<Preview>,
    /// The rule as it would be saved and the flow's address last asked about.
    pub asked: Option<(RedirectRule, Option<String>)>,
    /// The question waiting for the fields to rest: the tick it goes at.
    pub asking: Option<u64>,
    /// The addresses of the questions sent and not answered yet, oldest first.
    pub in_flight: std::collections::VecDeque<String>,
}

impl Default for RedirectPanel {
    fn default() -> Self {
        RedirectPanel {
            fields: std::array::from_fn(|_| field("").placeholder("keep")),
            on_host: false,
            taken: (u64::MAX, Vec::new()),
            offered: Vec::new(),
            offered_for: None,
            chosen: None,
            picker: select(Vec::new(), "").label("Captured flow"),
            preview: None,
            asked: None,
            asking: None,
            in_flight: std::collections::VecDeque::new(),
        }
    }
}

fn stop(stop: RedirectStop) -> RuleStop {
    RuleStop::Redirect(stop)
}

fn redirect_stop(at: RuleStop) -> Option<RedirectStop> {
    match at {
        RuleStop::Redirect(s) => Some(s),
        _ => None,
    }
}

/// The tooltip of a control of the panel, for the status bar (`rules::hint`).
pub fn hint(stop: RedirectStop) -> Option<&'static str> {
    send_it_to::title(stop)
}

/// The hook the scaffold calls (`specs::REDIRECT.tool_panel`).
pub const PANEL: ToolPanel<RedirectRule> = ToolPanel {
    stops: stops_of,
    typing: |e, at| match redirect_stop(at) {
        Some(RedirectStop::PreserveHost) | None => false,
        Some(RedirectStop::Picker) => e.draft.is_some(),
        Some(_) => true,
    },
    sync,
    answered,
    height: |e, _env, width| layout(e, width).total,
    rows_of: |e, at, width| {
        let l = layout(e, width);
        let row = match redirect_stop(at)? {
            RedirectStop::PreserveHost => l.check,
            // The picker brings the address asked and sent into view with it.
            RedirectStop::Picker => return Some((l.try_head, l.total)),
            part => l.part_row(part),
        };
        Some((row, row + 1))
    },
    draw,
    draw_popups: |f, frame, e, theme| {
        if e.redirect.picker.open {
            e.redirect.picker.draw_popup(f, frame, theme);
        }
    },
    key: |e, env, at, key, event| match redirect_stop(at) {
        Some(RedirectStop::Picker) => try_it::handle_key(e, env, key, event),
        Some(s) => send_it_to::handle_key(e, env, s, key, event),
        None => false,
    },
    mouse,
    paste: |e, env, at, text| {
        if let Some(s) = redirect_stop(at) {
            send_it_to::paste(e, env, s, text);
        }
    },
};

/// The panel's stops: the picker only while a flow is on offer.
fn stops_of(e: &RuleEditor<RedirectRule>) -> Vec<RuleStop> {
    if e.draft.is_none() {
        return Vec::new();
    }
    let mut stops: Vec<RuleStop> = [
        RedirectStop::Scheme,
        RedirectStop::Host,
        RedirectStop::Port,
        RedirectStop::Path,
        RedirectStop::Query,
        RedirectStop::PreserveHost,
    ]
    .map(stop)
    .to_vec();
    if try_it::flow(&e.redirect).is_some() {
        stops.push(stop(RedirectStop::Picker));
    }
    stops
}

/// Where the panel's pieces go, in rows from its top.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PanelLayout {
    /// The table's top border; its header follows, `header_h` rows, then the parts.
    pub table: u16,
    pub header_h: u16,
    /// "Keep the original Host header".
    pub check: u16,
    /// "Try it on a captured flow"; the picker's row and whether it wrapped under it.
    pub try_head: u16,
    pub picker: (u16, bool),
    /// The asked and sent box, or the line saying no flow matches.
    pub body: u16,
    pub total: u16,
}

impl PanelLayout {
    pub fn part_row(&self, part: RedirectStop) -> u16 {
        let at = match part {
            RedirectStop::Scheme => 0,
            RedirectStop::Host => 1,
            RedirectStop::Port => 2,
            RedirectStop::Path => 3,
            _ => 4,
        };
        self.table + 1 + self.header_h + at
    }
}

pub(crate) fn layout(e: &RuleEditor<RedirectRule>, width: u16) -> PanelLayout {
    let header_h = send_it_to::header_height(width);
    let table = 1;
    // The borders, the header and the five parts.
    let check = table + 2 + header_h + 5;
    let try_head = check + 2;
    let wraps = try_it::picker_wraps(&e.redirect, width);
    let picker = (try_head + u16::from(wraps), wraps);
    let body = picker.0 + 1;
    let body_h = if try_it::flow(&e.redirect).is_some() {
        4
    } else {
        1
    };
    PanelLayout {
        table,
        header_h,
        check,
        try_head,
        picker,
        body,
        total: body + body_h,
    }
}

/// The rows of the panel on screen: `skip` rows of it are scrolled away above `area`.
pub(crate) struct Rows {
    pub area: Rect,
    pub skip: u16,
}

impl Rows {
    /// Row `y` of the panel on screen, when it is.
    pub fn at(&self, y: u16) -> Option<Rect> {
        let y = y.checked_sub(self.skip)?;
        (y < self.area.height).then(|| Rect::new(self.area.x, self.area.y + y, self.area.width, 1))
    }
}

fn draw(
    f: &mut Frame,
    area: Rect,
    skip: u16,
    e: &mut RuleEditor<RedirectRule>,
    env: &mut Env,
    theme: &Theme,
) {
    if e.draft.is_none() || area.width < 12 {
        return;
    }
    let l = layout(e, area.width);
    let rows = Rows { area, skip };
    let focus = *env.focus;
    send_it_to::draw(f, &rows, &l, e, focus, env, theme);
    try_it::draw(f, &rows, &l, e, focus, env, theme);
}

/// Follows the draft: the fields show it, the host field splits a URL as it is left, and
/// the try-it preview follows the draft and the captured flows.
fn sync(e: &mut RuleEditor<RedirectRule>, env: &mut Env) {
    if e.draft.is_none() {
        return;
    }
    let on_host = *env.focus == Focus::Screen(ScreenPart::Rule(stop(RedirectStop::Host)));
    if e.redirect.on_host && !on_host {
        send_it_to::split_host(e, env.dirty);
    }
    e.redirect.on_host = on_host;
    send_it_to::show(e);
    try_it::sync(e, env);
}

fn answered(e: &mut RuleEditor<RedirectRule>, env: &mut Env, result: &HostResult) {
    if let HostResult::RedirectPreview(sent) = result {
        try_it::answered(e, env, sent.clone());
    }
}

/// A click on one of the panel's controls, or anywhere while the picker's list is open.
fn mouse(
    e: &mut RuleEditor<RedirectRule>,
    env: &mut Env,
    mouse: &MouseEvent,
    event: &Event,
) -> bool {
    if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
        return false;
    }
    if e.redirect.picker.open {
        try_it::click_popup(e, env, event);
        return true;
    }
    let at = Position::new(mouse.column, mouse.row);
    let Some(Target::Rule(RuleHit::Stop(RuleStop::Redirect(s)))) = env.frame.hit.at(at) else {
        return false;
    };
    // A press elsewhere while naming keeps the name, as the scaffold's own controls do.
    if e.renaming.is_some() {
        super::rules::editor::keep_name(e);
    }
    *env.focus = Focus::Screen(ScreenPart::Rule(stop(s)));
    *env.dirty = true;
    match s {
        RedirectStop::Picker => try_it::click(e, event),
        _ => send_it_to::click(e, env, s, event),
    }
    true
}

/// The terminal lost the focus: the host field lets go, as React's onBlur does when
/// another app is chosen.
pub fn focus_lost(model: &mut Model) {
    let on_host = model.focus == Focus::Screen(ScreenPart::Rule(stop(RedirectStop::Host)));
    if let Some(Shown::Redirect(e)) = &mut model.rules.shown {
        if on_host {
            send_it_to::split_host(e, &mut model.dirty);
        }
    }
}

/// A key the panel's field passes on: the window's Ctrl keys, Tab, Escape.
fn passes(key: &KeyEvent) -> bool {
    use crossterm::event::KeyCode;
    super::rules::window_key(key)
        || matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc)
}
