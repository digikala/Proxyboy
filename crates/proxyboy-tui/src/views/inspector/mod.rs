//! The inspector: `crates/proxyboy-app/src/views/inspector/mod.rs`
//! (`src/components/Inspector.tsx`). The focused flow's header, a banner for each rule
//! that touched it, what can be done with it, and its tabs (Summary, Request, Response,
//! Cookies, Auth), each pane with its own find box.
//!
//! Beside the table (`layout right`) it is one column: the header, the banners, the
//! actions and one pane showing any tab. Below the table (`layout bottom`, and under 100
//! columns) the header is one line and there are two panes: everything but the answer
//! on the left, the answer on the right. It starts over when it is not shown or shown in
//! another layout, and when no flow is shown (`model::inspector`).
//!
//! The detail of the focused flow is asked of the host (`HostRequest::GetFlow`) when the
//! focused row or its summary changes, and taken from `Msg::Host` in `detail_arrived`;
//! the previous flow stays on screen meanwhile. What each pane shows is worked out after
//! every message (`refresh`), so a draw only lays it out.
//!
//! Keys (D5): each pane is one stop of the window's Tab order (`Focus::Inspector(tab)`);
//! inside it Tab walks the app's own stops (the close button, the banners' Open rule,
//! the actions, the row of tabs, the row of parts, the find box, the content) before it
//! goes on. The rows of tabs and parts take Left and Right; buttons take Enter and
//! Space; the code view, the tree and the tables scroll with the arrows, the page keys
//! and the vim keys. Ctrl+F inside a pane opens its own find box (README Keys: "or a code
//! view's own find box"); in the box Enter is the next match and Shift+Enter the
//! previous (Down and Up too, for terminals that send Shift+Enter as Enter), Esc closes
//! it. Esc in a code view goes nowhere, as in the app; elsewhere it is the window's.
//!
//! The actions `mock`, `redirect` and `script` make a rule from the flow as the flow
//! table's menu does (`flow_table::run_flow_verb`); a tool that already touched the flow
//! opens its rule instead. `diff with…` is the app's `diff_with`.

pub mod draw;
pub mod key_value_table;
pub mod rows;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;

use proxyboy_core::flow::{BodyData, FlowState};
use proxyboy_core::FlowDetail;
use proxyboy_logic::diff_parts::{ComparePart, Side};
use proxyboy_logic::filters::TextField;
use proxyboy_logic::format::{
    format_bytes, parse_cookies, parse_form, parse_query, raw_request, raw_response, BodyLanguage,
    CookieKind,
};
use proxyboy_logic::tools::RuleTool;

use crate::actions::{self, Action};
use crate::model::inspector::{
    Act, Content, CookiePart, FindMode, Hit, InspectorState, Pane, PaneFind, Part, Parts,
    RequestPart, ResponsePart, Shown, Stop, Texts,
};
use crate::model::table::FlowVerb;
use crate::model::ui::{active_text_filter, RuleToolView, ToolTarget, View};
use crate::model::{Focus, InspectorTab, Model};
use crate::msg::HostRequest;
use crate::views::flow_table::run_flow_verb;
use crate::views::frame::capture_layout;
use crate::widgets::WidgetEvent;
use rows::{
    applied, auth_rows, body_find_mode, body_label, media_type, pretty, summary_rows, Applied,
};

/// The tabs in the app's order, with their labels.
pub const TOP_TABS: [(InspectorTab, &str); 5] = [
    (InspectorTab::Summary, "Summary"),
    (InspectorTab::Request, "Request"),
    (InspectorTab::Response, "Response"),
    (InspectorTab::Cookies, "Cookies"),
    (InspectorTab::Auth, "Auth"),
];

/// In two panes, everything but the answer is on the left.
pub const LEFT_TABS: [InspectorTab; 4] = [
    InspectorTab::Summary,
    InspectorTab::Request,
    InspectorTab::Cookies,
    InspectorTab::Auth,
];
pub const ALL_TABS: [InspectorTab; 5] = [
    InspectorTab::Summary,
    InspectorTab::Request,
    InspectorTab::Response,
    InspectorTab::Cookies,
    InspectorTab::Auth,
];

pub fn tab_label(tab: InspectorTab) -> &'static str {
    TOP_TABS
        .iter()
        .find(|(t, _)| *t == tab)
        .map_or("", |(_, label)| label)
}

// ---------------------------------------------------------------- after every message

/// Keeps the inspector in step with the model: mounted while capture shows it, the
/// detail asked for when the focused flow changes, the find row's search followed, and
/// what each pane shows worked out. True when the screen changed.
#[must_use]
pub fn refresh(model: &mut Model) -> bool {
    let layout = if model.ui.view == View::Capture {
        capture_layout(model, model.size.0).inspector
    } else {
        None
    };
    let Some(layout) = layout else {
        if model.inspector.mounted.is_some() {
            model.inspector = InspectorState::default();
        }
        return false;
    };
    // Mounting alone changes nothing on screen: it shows what it shows once the detail
    // is in.
    if model.inspector.mounted != Some(layout) {
        model.inspector = InspectorState {
            mounted: Some(layout),
            ..InspectorState::default()
        };
    }
    sync_detail(model);
    let dirty = follow_search(model);
    prepare(model);
    keep_focus(model);
    dirty
}

/// `useFlowDetail`: asks for the full flow when the focused row or its summary changes.
fn sync_detail(model: &mut Model) {
    let id = model.ui.focused_id;
    let stamp = id.and_then(|id| {
        model
            .flows
            .by_id
            .get(&id)
            .map(|flow| (flow.state, flow.status, flow.response_size))
    });
    let state = &mut model.inspector;
    if let Some((id, chosen)) = state.fetch {
        if model.ticks > chosen {
            state.fetch = None;
            state.waiting = Some(id);
            model.requests.push(HostRequest::GetFlow(id));
        }
    }
    if id == state.shown && stamp == state.stamp {
        return;
    }
    if id != state.shown {
        // The find position restarts when another flow is shown.
        for find in &mut state.finds {
            find.index = 0;
        }
    }
    state.shown = id;
    state.stamp = stamp;
    // Null for a trace line too: lines share the flows' id sequence.
    let (Some(id), Some(_)) = (id, stamp) else {
        state.fetch = None;
        state.waiting = None;
        if state.detail.is_some() {
            let _ = set_detail(state, None);
            model.dirty = true;
        }
        return;
    };
    state.fetch = Some((id, model.ticks));
}

/// The host's answer to `getFlow`, for the flow the inspector waits for.
pub fn detail_arrived(model: &mut Model, id: u64, detail: Option<Box<FlowDetail>>) {
    let state = &mut model.inspector;
    let wanted = state.waiting == Some(id) || state.fetch.is_some_and(|(f, _)| f == id);
    if !wanted {
        return;
    }
    state.waiting = None;
    state.fetch = None;
    model.dirty |= set_detail(&mut model.inspector, detail.map(|d| *d));
}

#[must_use]
fn set_detail(state: &mut InspectorState, detail: Option<FlowDetail>) -> bool {
    if detail.is_none() && state.detail.is_some() {
        // The flow's own view goes away with it: what was chosen in it starts over.
        state.tab = InspectorTab::Response;
        state.left_tab = InspectorTab::Request;
        state.parts = Parts::default();
        state.finds = Default::default();
        state.searched = None;
        state.table_offsets = [0; 2];
    }
    state.detail = detail.map(Rc::new);
    state.texts = Texts::default();
    true
}

/// A search inside headers or bodies names where its hits are: show that part, where
/// the pane's find box (seeded with the same text) has them marked.
#[must_use]
fn follow_search(model: &mut Model) -> bool {
    if model.inspector.detail.is_none() {
        return false;
    }
    let text = active_text_filter(&model.ui.filter, model.ui.find_open);
    let state = &mut model.inspector;
    let mut dirty = false;
    for pane in [Pane::Request, Pane::Response] {
        let seed = if text.enabled && pane.seeded_by(text.field) {
            text.text.trim().to_string()
        } else {
            String::new()
        };
        let find = &mut state.finds[pane.at()];
        if seed == find.seed {
            continue;
        }
        find.seed = seed.clone();
        if seed.is_empty() {
            continue;
        }
        find.field.set_text(seed);
        find.index = 0;
        find.open = true;
        dirty = true;
    }
    let searched = (text.enabled && !text.text.trim().is_empty()).then_some(text.field);
    if searched != state.searched {
        state.searched = searched;
        dirty = true;
        match searched {
            Some(field @ (TextField::RequestHeader | TextField::RequestBody)) => {
                state.tab = InspectorTab::Request;
                state.left_tab = InspectorTab::Request;
                state.parts.request = if field == TextField::RequestHeader {
                    RequestPart::Headers
                } else {
                    RequestPart::Body
                };
            }
            Some(field @ (TextField::ResponseHeader | TextField::ResponseBody)) => {
                state.tab = InspectorTab::Response;
                state.parts.response = if field == TextField::ResponseHeader {
                    ResponsePart::Headers
                } else {
                    ResponsePart::Body
                };
            }
            _ => {}
        }
    }
    dirty
}

/// Works out what each pane in view shows, filling the code views and the tree.
fn prepare(model: &mut Model) {
    let Some(detail) = model.inspector.detail.clone() else {
        model.inspector.panes = [None, None];
        model.inspector.tree.unmount();
        return;
    };
    let applied = applied(&detail.summary, model.app.rules.as_ref());
    let mut tree_shown = false;
    let mut panes = [None, None];
    for (pane, tab) in model.inspector.panes_in_view() {
        let shown = show(
            &mut model.inspector,
            pane,
            tab,
            &detail,
            &applied,
            &mut tree_shown,
        );
        panes[pane.at()] = Some(shown);
    }
    // A tree that is not shown is unmounted in the web UI, so it starts over.
    if !tree_shown {
        model.inspector.tree.unmount();
    }
    model.inspector.panes = panes;
}

/// The find box of `pane` handed to its code view, and the matches counted.
fn apply_find(state: &mut InspectorState, pane: Pane) -> usize {
    let find = &state.finds[pane.at()];
    let wanted = find.open.then(|| (find.query().to_string(), find.index));
    let code = &mut state.codes[pane.at()];
    code.set_find(wanted.as_ref().map(|(q, i)| (q.as_str(), *i)));
    code.match_count()
}

/// The body in `pane`'s code view, or the sentence that stands in for it.
fn body_view(
    state: &mut InspectorState,
    pane: Pane,
    body: Option<&BodyData>,
    content_type: Option<&str>,
    empty: &str,
) -> Content {
    let Some(body) = body.filter(|b| b.size > 0) else {
        return Content::Empty(empty.to_string());
    };
    let kind = media_type(content_type);
    // The app draws an image; a terminal says what it is.
    if body.base64.is_some() && kind.starts_with("image/") {
        return Content::Empty(format!("{kind} · {}", format_bytes(Some(body.size))));
    }
    if body.text.is_none() {
        let kind = if kind.is_empty() {
            "unknown type".to_string()
        } else {
            kind
        };
        return Content::Empty(format!(
            "Binary data · {kind} · {}",
            format_bytes(Some(body.size))
        ));
    }
    let slot = match pane {
        Pane::Request => &mut state.texts.request_body,
        Pane::Response => &mut state.texts.response_body,
    };
    let (text, language) = slot
        .get_or_insert_with(|| {
            let (text, language) = pretty(Some(body), content_type);
            (Rc::from(text), language)
        })
        .clone();
    state.codes[pane.at()].set_content(text, language);
    Content::Code {
        truncated: body.truncated,
    }
}

fn raw_view(state: &mut InspectorState, pane: Pane, flow: &FlowDetail) -> Content {
    let text = match pane {
        Pane::Request => state
            .texts
            .raw_request
            .get_or_insert_with(|| Rc::from(raw_request(flow)))
            .clone(),
        Pane::Response => state
            .texts
            .raw_response
            .get_or_insert_with(|| Rc::from(raw_response(flow)))
            .clone(),
    };
    state.codes[pane.at()].set_content(text, BodyLanguage::Http);
    Content::Code { truncated: false }
}

/// What `tab` shows in `pane`: the row of parts, the content, how it is searched and its
/// count of matches (`show` of the app).
fn show(
    state: &mut InspectorState,
    pane: Pane,
    tab: InspectorTab,
    flow: &FlowDetail,
    applied: &[Applied],
    tree_shown: &mut bool,
) -> Shown {
    let query = state.finds[pane.at()].query().to_string();
    let table = |rows: Vec<proxyboy_core::flow::Header>, empty: &'static str| {
        let count = key_value_table::visible(&rows, &query).1;
        (Content::Table { rows, empty }, count)
    };
    let s = &flow.summary;
    let shown = |content, mode, what, count| Shown {
        mode,
        what,
        count,
        parts: None,
        content,
    };
    match tab {
        InspectorTab::Summary => {
            let (content, count) = table(summary_rows(flow, applied), "Nothing to show");
            shown(content, FindMode::Filter, "summary", count)
        }
        InspectorTab::Auth => {
            let (content, count) =
                table(auth_rows(&flow.request_headers), "No Authorization header");
            shown(content, FindMode::Filter, "auth", count)
        }
        InspectorTab::Cookies => {
            let sent = parse_cookies(&flow.request_headers, CookieKind::Request);
            let set = parse_cookies(&flow.response_headers, CookieKind::Response);
            let choices = vec![
                (
                    Part::Cookies(CookiePart::Sent),
                    format!("sent {}", sent.len()),
                ),
                (Part::Cookies(CookiePart::Set), format!("set {}", set.len())),
            ];
            let (content, count) = match state.parts.cookies {
                CookiePart::Sent => table(sent, "No cookies sent"),
                CookiePart::Set => table(set, "The answer set no cookies"),
            };
            Shown {
                parts: Some((choices, Part::Cookies(state.parts.cookies))),
                ..shown(content, FindMode::Filter, "cookies", count)
            }
        }
        InspectorTab::Request => {
            let content_type = s.request_content_type.as_deref();
            let query_rows = parse_query(&s.url);
            let form = content_type
                .unwrap_or("")
                .contains("x-www-form-urlencoded")
                .then(|| {
                    flow.request_body
                        .as_ref()
                        .and_then(|b| b.text.clone())
                        .filter(|text| !text.is_empty())
                })
                .flatten();
            let choices = vec![
                (
                    Part::Request(RequestPart::Headers),
                    format!("headers {}", flow.request_headers.len()),
                ),
                (
                    Part::Request(RequestPart::Query),
                    format!("query {}", query_rows.len()),
                ),
                (
                    Part::Request(RequestPart::Body),
                    if form.is_some() {
                        "body · form".to_string()
                    } else {
                        body_label(flow.request_body.as_ref(), content_type)
                    },
                ),
                (Part::Request(RequestPart::Raw), "raw".to_string()),
            ];
            let part = state.parts.request;
            let (content, mode, count) = match part {
                RequestPart::Headers => {
                    let (c, n) = table(flow.request_headers.clone(), "No request headers");
                    (c, FindMode::Filter, n)
                }
                RequestPart::Query => {
                    let (c, n) = table(query_rows, "No query parameters");
                    (c, FindMode::Filter, n)
                }
                RequestPart::Raw => {
                    let c = raw_view(state, pane, flow);
                    (c, FindMode::Step, apply_find(state, pane))
                }
                RequestPart::Body => match &form {
                    Some(form) => {
                        let (c, n) = table(parse_form(form), "Empty form");
                        (c, FindMode::Filter, n)
                    }
                    None => {
                        let mode = body_find_mode(flow.request_body.as_ref());
                        let c = body_view(
                            state,
                            pane,
                            flow.request_body.as_ref(),
                            content_type,
                            "This request has no body",
                        );
                        (c, mode, apply_find(state, pane))
                    }
                },
            };
            let what = match part {
                RequestPart::Headers => "headers",
                RequestPart::Query => "query",
                RequestPart::Body => "body",
                RequestPart::Raw => "raw",
            };
            Shown {
                parts: Some((choices, Part::Request(part))),
                ..shown(content, mode, what, count)
            }
        }
        InspectorTab::Response => {
            let part = state.parts.response;
            let content_type = s.response_content_type.as_deref();
            let (content, mode, count) = if s.state == FlowState::Failed {
                let error = s.error.as_deref().unwrap_or("unknown error");
                (
                    Content::Empty(format!("The flow failed: {error}")),
                    FindMode::None,
                    0,
                )
            } else if s.status.is_none() {
                (
                    Content::Empty("Waiting for the answer…".to_string()),
                    FindMode::None,
                    0,
                )
            } else {
                match part {
                    ResponsePart::Headers => {
                        let (c, n) = table(flow.response_headers.clone(), "No response headers");
                        (c, FindMode::Filter, n)
                    }
                    ResponsePart::Body => {
                        let mode = body_find_mode(flow.response_body.as_ref());
                        let c = body_view(
                            state,
                            pane,
                            flow.response_body.as_ref(),
                            content_type,
                            "This response has no body",
                        );
                        (c, mode, apply_find(state, pane))
                    }
                    ResponsePart::Raw => {
                        let c = raw_view(state, pane, flow);
                        (c, FindMode::Step, apply_find(state, pane))
                    }
                    ResponsePart::Tree => {
                        let text = flow
                            .response_body
                            .as_ref()
                            .and_then(|b| b.text.as_deref())
                            .filter(|text| !text.is_empty());
                        let content = match text {
                            Some(text) => {
                                *tree_shown = true;
                                let _ = state.tree.set_text(text);
                                Content::Tree
                            }
                            None => Content::Empty("No JSON body".to_string()),
                        };
                        (content, FindMode::None, 0)
                    }
                }
            };
            let what = match part {
                ResponsePart::Headers => "headers",
                ResponsePart::Body => "body",
                ResponsePart::Tree => "tree",
                ResponsePart::Raw => "raw",
            };
            let choices = vec![
                (
                    Part::Response(ResponsePart::Headers),
                    format!("headers {}", flow.response_headers.len()),
                ),
                (
                    Part::Response(ResponsePart::Body),
                    body_label(flow.response_body.as_ref(), content_type),
                ),
                (Part::Response(ResponsePart::Tree), "tree".to_string()),
                (Part::Response(ResponsePart::Raw), "raw".to_string()),
            ];
            Shown {
                parts: Some((choices, Part::Response(part))),
                ..shown(content, mode, what, count)
            }
        }
    }
}

// ---------------------------------------------------------------- focus

/// The inspector's stops in the window's Tab order: its one column, or its two panes.
pub fn stops(model: &Model) -> Vec<Focus> {
    let state = &model.inspector;
    if state.detail.is_none() || state.stacked() {
        vec![Focus::Inspector(state.tab)]
    } else {
        vec![
            Focus::Inspector(state.left_tab),
            Focus::Inspector(InspectorTab::Response),
        ]
    }
}

/// The window's focus for `pane`.
fn window_focus(state: &InspectorState, pane: Pane) -> Focus {
    if state.stacked() {
        Focus::Inspector(state.tab)
    } else {
        match pane {
            Pane::Request => Focus::Inspector(state.left_tab),
            Pane::Response => Focus::Inspector(InspectorTab::Response),
        }
    }
}

/// The pane that has the keys, if the inspector has them and shows a flow.
pub fn focused_pane(model: &Model) -> Option<Pane> {
    let Focus::Inspector(tab) = model.focus else {
        return None;
    };
    let state = &model.inspector;
    state.detail.as_ref()?;
    Some(if state.stacked() {
        InspectorState::pane_of(state.tab)
    } else {
        InspectorState::pane_of(tab)
    })
}

/// Whether the keys are in a pane's find field (App.tsx `isTyping`).
pub fn typing(model: &Model) -> bool {
    focused_pane(model).is_some_and(|pane| {
        model.inspector.stop == Stop::Find && model.inspector.finds[pane.at()].open
    })
}

/// The stops inside `pane` that Tab walks, in the order of the page.
pub fn inner_stops(model: &Model, pane: Pane) -> Vec<Stop> {
    let state = &model.inspector;
    let Some(detail) = &state.detail else {
        return Vec::new();
    };
    let applied = applied(&detail.summary, model.app.rules.as_ref());
    let rules = applied
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.found.is_some())
        .map(|(i, _)| Stop::OpenRule(i));
    let acts = [Act::Mock, Act::Redirect, Act::Script, Act::Diff].map(Stop::Action);
    let mut stops = Vec::new();
    if state.stacked() {
        stops.push(Stop::Close);
        stops.extend(rules);
        stops.extend(acts);
    } else if pane == Pane::Request {
        // The header line: the actions, then the close button; the banners under it.
        stops.extend(acts);
        stops.push(Stop::Close);
        stops.extend(rules);
    }
    stops.push(Stop::Tabs);
    let shown = state.panes[pane.at()].as_ref();
    if shown.is_some_and(|s| s.parts.is_some()) {
        stops.push(Stop::Parts);
    }
    stops.push(Stop::Find);
    let content = shown.is_some_and(|s| match &s.content {
        Content::Code { .. } => true,
        Content::Tree => state.tree.is_valid(),
        Content::Table { rows, .. } => !rows.is_empty(),
        Content::Empty(_) => false,
    });
    if content {
        stops.push(Stop::Content);
    }
    stops
}

/// A focus left on a stop that went (a tab changed under it, the panes changed) goes to
/// the same pane's stop; the stop inside it to the content, or the row of tabs.
fn keep_focus(model: &mut Model) {
    let Focus::Inspector(tab) = model.focus else {
        return;
    };
    let all = stops(model);
    if !all.contains(&model.focus) {
        let pane = InspectorState::pane_of(tab);
        let wanted = window_focus(&model.inspector, pane);
        model.focus = if all.contains(&wanted) {
            wanted
        } else {
            all[0]
        };
    }
    if let Some(pane) = focused_pane(model) {
        let inner = inner_stops(model, pane);
        if !inner.contains(&model.inspector.stop) {
            model.inspector.stop = if inner.contains(&Stop::Content) {
                Stop::Content
            } else {
                Stop::Tabs
            };
        }
    }
}

/// Tab or Shift+Tab brought the window's focus onto a pane: its first stop, or its last.
pub fn entered(model: &mut Model, forward: bool) {
    let Some(pane) = focused_pane(model) else {
        return;
    };
    let inner = inner_stops(model, pane);
    let stop = if forward { inner.first() } else { inner.last() };
    if let Some(stop) = stop {
        model.inspector.stop = *stop;
    }
}

fn choose_tab(model: &mut Model, next: InspectorTab) {
    let pane = focused_pane(model);
    let state = &mut model.inspector;
    state.tab = next;
    if next != InspectorTab::Response {
        state.left_tab = next;
    }
    // The window's stop for the pane follows the tab it shows.
    if let Some(pane) = pane {
        model.focus = window_focus(state, pane);
    }
    model.dirty = true;
}

fn choose_part(model: &mut Model, part: Part) {
    let parts = &mut model.inspector.parts;
    match part {
        Part::Request(p) => parts.request = p,
        Part::Response(p) => parts.response = p,
        Part::Cookies(p) => parts.cookies = p,
    }
    model.dirty = true;
}

/// The tabs a pane offers.
fn tab_choices(state: &InspectorState, pane: Pane) -> &'static [InspectorTab] {
    if state.stacked() {
        &ALL_TABS
    } else if pane == Pane::Response {
        &[InspectorTab::Response]
    } else {
        &LEFT_TABS
    }
}

fn tab_shown(state: &InspectorState, pane: Pane) -> InspectorTab {
    if state.stacked() {
        state.tab
    } else if pane == Pane::Response {
        InspectorTab::Response
    } else {
        state.left_tab
    }
}

// ---------------------------------------------------------------- find

fn can_step(state: &InspectorState, pane: Pane) -> bool {
    state.panes[pane.at()]
        .as_ref()
        .is_some_and(|shown| shown.mode == FindMode::Step && shown.count > 0)
}

fn step(model: &mut Model, pane: Pane, delta: isize) {
    if can_step(&model.inspector, pane) {
        model.inspector.finds[pane.at()].index += delta;
        model.dirty = true;
    }
}

/// Opens the pane's find box and puts the keyboard in it.
pub fn focus_find(model: &mut Model, pane: Pane) {
    let state = &mut model.inspector;
    state.finds[pane.at()].open = true;
    state.stop = Stop::Find;
    model.focus = window_focus(state, pane);
    model.dirty = true;
}

fn close_find(model: &mut Model, pane: Pane) {
    let state = &mut model.inspector;
    state.finds[pane.at()] = PaneFind {
        seed: std::mem::take(&mut state.finds[pane.at()].seed),
        ..PaneFind::default()
    };
    // The keyboard stays in the pane, on the line that opens the box again.
    state.stop = Stop::Find;
    model.dirty = true;
}

// ---------------------------------------------------------------- the keyboard

/// Keys while a pane has the focus. True when the inspector took the key; the window's
/// table gets the rest (Tab past the last stop, Esc outside a field, the global keys).
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    let Some(pane) = focused_pane(model) else {
        return false;
    };
    let inner = inner_stops(model, pane);
    if inner.is_empty() {
        return false;
    }
    if !inner.contains(&model.inspector.stop) {
        model.inspector.stop = inner[0];
    }
    let stop = model.inspector.stop;
    let at = inner.iter().position(|s| *s == stop).unwrap_or(0);
    if actions::is(Action::FocusNext, key) {
        let Some(next) = inner.get(at + 1) else {
            return false;
        };
        model.inspector.stop = *next;
        model.dirty = true;
        return true;
    }
    if actions::is(Action::FocusPrevious, key) {
        if at == 0 {
            return false;
        }
        model.inspector.stop = inner[at - 1];
        model.dirty = true;
        return true;
    }
    if stop.in_pane() && actions::is(Action::Find, key) {
        focus_find(model, pane);
        return true;
    }
    let state = &mut model.inspector;
    match stop {
        Stop::Find if state.finds[pane.at()].open => find_key(model, pane, key, event),
        Stop::Find | Stop::Close | Stop::Action(_) | Stop::OpenRule(_)
            if crate::widgets::is_activate(key) =>
        {
            press(model, stop, pane);
            true
        }
        Stop::Tabs | Stop::Parts => {
            let forward = match key.code {
                KeyCode::Right => true,
                KeyCode::Left => false,
                _ => return false,
            };
            if stop == Stop::Tabs {
                let choices = tab_choices(state, pane);
                let now = tab_shown(state, pane);
                let i = choices.iter().position(|t| *t == now).unwrap_or(0);
                let next = wrap(i, choices.len(), forward);
                choose_tab(model, choices[next]);
            } else if let Some((choices, part)) = state.panes[pane.at()]
                .as_ref()
                .and_then(|s| s.parts.clone())
            {
                let i = choices.iter().position(|(p, _)| *p == part).unwrap_or(0);
                let next = wrap(i, choices.len(), forward);
                choose_part(model, choices[next].0);
            }
            true
        }
        Stop::Content => content_key(model, pane, key),
        _ => false,
    }
}

/// A choice of a row that starts at its `start`th choice, as an index of all of them.
fn shifted(event: WidgetEvent, start: usize) -> WidgetEvent {
    match event {
        WidgetEvent::Selected(i) => WidgetEvent::Selected(i + start),
        other => other,
    }
}

fn wrap(at: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        0
    } else if forward {
        (at + 1) % count
    } else {
        (at + count - 1) % count
    }
}

/// The find field: Enter and Shift+Enter step, Down and Up too, Esc closes the box.
fn find_key(model: &mut Model, pane: Pane, key: &KeyEvent, event: &Event) -> bool {
    match key.code {
        KeyCode::Enter => {
            let delta = if key.modifiers.contains(KeyModifiers::SHIFT) {
                -1
            } else {
                1
            };
            step(model, pane, delta);
            return true;
        }
        KeyCode::Down => {
            step(model, pane, 1);
            return true;
        }
        KeyCode::Up => {
            step(model, pane, -1);
            return true;
        }
        KeyCode::Esc => {
            close_find(model, pane);
            return true;
        }
        _ => {}
    }
    let find = &mut model.inspector.finds[pane.at()];
    let before = find.query().to_string();
    find.field.focused = true;
    match find.field.handle(event) {
        Some(WidgetEvent::Changed) => {
            if find.query() != before {
                find.index = 0;
            }
            model.dirty = true;
            true
        }
        // The field took it (the cursor moved) or it was a key the field has no use for.
        _ => {
            let consumed = matches!(
                key.code,
                KeyCode::Left
                    | KeyCode::Right
                    | KeyCode::Home
                    | KeyCode::End
                    | KeyCode::Backspace
                    | KeyCode::Delete
            ) || matches!(key.code, KeyCode::Char(_))
                && !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            if consumed {
                model.dirty = true;
            }
            consumed
        }
    }
}

/// What the part shows takes the scrolling keys.
fn content_key(model: &mut Model, pane: Pane, key: &KeyEvent) -> bool {
    let state = &mut model.inspector;
    let Some(shown) = state.panes[pane.at()].as_ref() else {
        return false;
    };
    let took = match &shown.content {
        Content::Code { .. } => {
            // A code view keeps Escape (App.tsx: "a code editor uses Escape itself").
            key.code == KeyCode::Esc || state.codes[pane.at()].handle_key(key)
        }
        Content::Tree => state.tree.handle_key(key),
        Content::Table { rows, .. } => {
            let total = key_value_table::row_count(rows, state.finds[pane.at()].query());
            key_value_table::handle_key(
                key,
                &mut state.table_offsets[pane.at()],
                state.table_heights[pane.at()],
                total,
            )
        }
        Content::Empty(_) => false,
    };
    if took {
        model.dirty = true;
    }
    took
}

// ---------------------------------------------------------------- the buttons

/// A button pressed, by Enter, Space or a click.
fn press(model: &mut Model, stop: Stop, pane: Pane) {
    match stop {
        Stop::Close => model.dirty |= model.ui.close_detail(),
        Stop::Action(act) => run_action(model, act),
        Stop::OpenRule(i) => {
            let Some(detail) = model.inspector.detail.clone() else {
                return;
            };
            let applied = applied(&detail.summary, model.app.rules.as_ref());
            if let Some(rule) = applied.get(i).filter(|rule| rule.found.is_some()) {
                open_tool(model, rule.tool, rule.rule_id.clone());
            }
        }
        Stop::Find => focus_find(model, pane),
        Stop::Tabs | Stop::Parts | Stop::Content => {}
    }
}

/// `open_tool` of the app's commands.rs: the tool's screen at the rule.
fn open_tool(model: &mut Model, tool: RuleTool, rule_id: Option<String>) {
    let view = match tool {
        RuleTool::Mock => RuleToolView::Mock,
        RuleTool::Redirect => RuleToolView::Redirect,
        RuleTool::Script => RuleToolView::Script,
        RuleTool::Expose => RuleToolView::Expose,
    };
    model.dirty |= model.ui.open_tool_view(
        view,
        ToolTarget {
            rule_id,
            ..ToolTarget::default()
        },
    );
}

/// What can be done with the flow. A tool that already touched it opens the rule that
/// did.
fn run_action(model: &mut Model, act: Act) {
    let Some(detail) = model.inspector.detail.clone() else {
        return;
    };
    let (tool, verb) = match act {
        Act::Mock => (RuleTool::Mock, FlowVerb::Mock),
        Act::Redirect => (RuleTool::Redirect, FlowVerb::Redirect),
        Act::Script => (RuleTool::Script, FlowVerb::Script),
        Act::Diff => return diff_with(model, detail.summary.id),
    };
    match rule_of(&applied(&detail.summary, model.app.rules.as_ref()), tool) {
        Some(rule_id) => open_tool(model, tool, rule_id),
        None => run_flow_verb(model, verb, &detail.summary, Some(&detail)),
    }
}

/// The rule of `tool` that touched the flow and still exists.
pub fn rule_of(applied: &[Applied], tool: RuleTool) -> Option<Option<String>> {
    applied
        .iter()
        .find(|rule| rule.tool == tool && rule.found.is_some())
        .map(|rule| rule.rule_id.clone())
}

/// `diff_with` of the app: the two selected flows' answers, or this flow's answer on the
/// left of Diff.
fn diff_with(model: &mut Model, id: u64) {
    if let [a, b] = model.ui.selected() {
        let ids = [*a, *b];
        return model.diff_flows(ids, ComparePart::Response);
    }
    model.diff_load_flow(Side::Left, id, ComparePart::Response);
    model.dirty |= model.ui.set_view(View::Diff);
}

// ---------------------------------------------------------------- the mouse

/// The mouse over the inspector: a click focuses and presses, the wheel scrolls what is
/// under it. True when it was over the inspector.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    if !model.inspector.area.contains(at) {
        return false;
    }
    let event = Event::Mouse(*mouse);
    let hit = model.inspector.hit_at(at);
    match mouse.kind {
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            if let Some(Hit::Content(pane)) = hit {
                wheel(model, pane, mouse);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => click(model, hit, &event, mouse),
        _ => {}
    }
    true
}

fn wheel(model: &mut Model, pane: Pane, mouse: &MouseEvent) {
    let state = &mut model.inspector;
    let Some(shown) = state.panes[pane.at()].as_ref() else {
        return;
    };
    let down = mouse.kind == MouseEventKind::ScrollDown;
    match &shown.content {
        Content::Code { .. } => {
            let _ = state.codes[pane.at()].handle_mouse(mouse);
        }
        Content::Tree => {
            let _ = state.tree.handle_mouse(mouse);
        }
        Content::Table { rows, .. } => {
            let total = key_value_table::row_count(rows, state.finds[pane.at()].query());
            let max = total.saturating_sub(state.table_heights[pane.at()]);
            let offset = &mut state.table_offsets[pane.at()];
            *offset = if down {
                (*offset + 3).min(max)
            } else {
                offset.saturating_sub(3)
            };
        }
        Content::Empty(_) => return,
    }
    model.dirty = true;
}

fn click(model: &mut Model, hit: Option<Hit>, event: &Event, mouse: &MouseEvent) {
    let Some(hit) = hit else {
        return;
    };
    // The pane a control is in (the header's belong to the first).
    let pane = match hit {
        Hit::Tabs(p)
        | Hit::Parts(p)
        | Hit::FindOpen(p)
        | Hit::FindField(p)
        | Hit::FindPrevious(p)
        | Hit::FindNext(p)
        | Hit::FindClose(p)
        | Hit::Content(p)
        | Hit::Pane(p) => p,
        Hit::Close | Hit::Action(_) | Hit::OpenRule(_) => {
            if model.inspector.stacked() {
                InspectorState::pane_of(model.inspector.tab)
            } else {
                Pane::Request
            }
        }
    };
    let focus = window_focus(&model.inspector, pane);
    if model.focus != focus {
        model.focus = focus;
    }
    model.dirty = true;
    match hit {
        Hit::Close => press(model, Stop::Close, pane),
        Hit::Action(act) => {
            model.inspector.stop = Stop::Action(act);
            press(model, Stop::Action(act), pane)
        }
        Hit::OpenRule(i) => {
            model.inspector.stop = Stop::OpenRule(i);
            press(model, Stop::OpenRule(i), pane)
        }
        Hit::Tabs(p) => {
            model.inspector.stop = Stop::Tabs;
            let state = &mut model.inspector;
            let choices = tab_choices(state, p);
            if let Some(Some(WidgetEvent::Selected(i))) = state.tab_rows[p.at()]
                .as_mut()
                .map(|(row, start)| row.handle(event).map(|e| shifted(e, *start)))
            {
                if let Some(tab) = choices.get(i) {
                    choose_tab(model, *tab);
                }
            }
        }
        Hit::Parts(p) => {
            model.inspector.stop = Stop::Parts;
            let state = &mut model.inspector;
            let chosen = state.part_rows[p.at()]
                .as_mut()
                .map(|(row, start)| row.handle(event).map(|e| shifted(e, *start)));
            let choices = state.panes[p.at()]
                .as_ref()
                .and_then(|s| s.parts.as_ref().map(|(c, _)| c.clone()));
            if let (Some(Some(WidgetEvent::Selected(i))), Some(choices)) = (chosen, choices) {
                if let Some((part, _)) = choices.get(i) {
                    choose_part(model, *part);
                }
            }
        }
        Hit::FindOpen(p) | Hit::FindField(p) => {
            focus_find(model, p);
            let find = &mut model.inspector.finds[p.at()];
            find.field.focused = true;
            let _ = find.field.handle(event);
        }
        Hit::FindPrevious(p) => step(model, p, -1),
        Hit::FindNext(p) => step(model, p, 1),
        Hit::FindClose(p) => close_find(model, p),
        Hit::Content(p) => {
            model.inspector.stop = Stop::Content;
            if matches!(
                model.inspector.panes[p.at()].as_ref().map(|s| &s.content),
                Some(Content::Tree)
            ) {
                let _ = model.inspector.tree.handle_mouse(mouse);
            }
        }
        Hit::Pane(_) => {}
    }
}
