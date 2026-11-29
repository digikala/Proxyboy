//! The inspector: `src/components/Inspector.tsx`. The focused flow's header, a banner
//! for each rule that touched it, what can be done with it, and its tabs (Summary,
//! Request, Response, Cookies, Auth), each pane with its own find box.
//!
//! The frame makes one per layout and drops it when it is not shown
//! (`Inspector::view`), as App.tsx mounts it keyed by the layout: what is chosen in it
//! (tabs, parts, find boxes) starts over then, and when no flow is shown.
//!
//! The actions `mock`, `redirect`, `script` and `diff with…` on a flow are the flow
//! actions of `commands.rs` (`src/features/flowActions.ts`).

pub mod json_tree;
pub mod key_value_table;

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, font, img, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, Focusable as _,
    FontWeight, Image, ImageFormat, Pixels, SharedString, StyledText, Subscription, Task, TextRun,
    Window,
};
use gpui_base::SelectableText;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::ElementExt as _;
use proxyboy_core::flow::{BodyData, Header};
use proxyboy_core::flow::{FlowSource, FlowState};
use proxyboy_core::{FlowDetail, FlowSummary, Rules};

use crate::actions::Back;
use crate::assets;
use crate::bridge;
use crate::commands::{diff_with, mock_from_flow, open_tool, redirect_from_flow, script_from_flow};
use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use crate::model::ui::{active_text_filter, DetailLayout, Ui};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::code_view::{
    CodeView, CodeViewOptions, FindInPane, CONTEXT as CODE_VIEW, MAX_FIND_MATCHES,
};
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::empty_state::empty_state;
use crate::widgets::icon_button::icon_button;
use crate::widgets::kbd::kbd;
use crate::widgets::reveal::{reveal, stop};
use crate::widgets::splitter::{splitter, Direction, Fixed, SplitterOptions, SplitterState};
use crate::widgets::status_color::status_color;
use crate::widgets::tabs::{tabs, TabsVariant};
use crate::widgets::tag::tag;
use crate::widgets::tooltip::tooltip;
use json_tree::JsonTree;
use key_value_table::{key_value_table, visible};
use proxyboy_logic::filters::TextField;
use proxyboy_logic::format::{
    format_bytes, format_clock_local, format_duration, header_value, language_for, parse_cookies,
    parse_form, parse_query, pretty_body, pretty_json, raw_request, raw_response, BodyLanguage,
    CookieKind,
};
use proxyboy_logic::tools::{applied_rules, rule_title, AnyRule, RuleTool};

// ---------------------------------------------------------------- tabs

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TopTab {
    Summary,
    Request,
    Response,
    Cookies,
    Auth,
}

const TOP_TABS: [(TopTab, &str); 5] = [
    (TopTab::Summary, "Summary"),
    (TopTab::Request, "Request"),
    (TopTab::Response, "Response"),
    (TopTab::Cookies, "Cookies"),
    (TopTab::Auth, "Auth"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestPart {
    Headers,
    Query,
    Body,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResponsePart {
    Headers,
    Body,
    Tree,
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CookiePart {
    Sent,
    Set,
}

/// A part of a tab, as the row of parts offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Request(RequestPart),
    Response(ResponsePart),
    Cookies(CookiePart),
}

/// Which part of each tab is shown. Kept above the panes, so it stays as one flow follows
/// another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    request: RequestPart,
    response: ResponsePart,
    cookies: CookiePart,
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
enum FindMode {
    /// Matches can be stepped through (text views).
    Step,
    /// Matching rows are shown, there is nothing to step to (tables).
    Filter,
    /// The current view has no text to search (images, the tree, an empty body).
    None,
}

/// The two panes and their find boxes: everything but the answer is on the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Request,
    Response,
}

impl Pane {
    fn at(self) -> usize {
        match self {
            Pane::Request => 0,
            Pane::Response => 1,
        }
    }

    /// Full-text filter scopes whose text is copied into this pane's find box, so a flow
    /// found by a body search opens with the hit marked.
    fn seeded_by(self, field: TextField) -> bool {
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
struct PaneFind {
    open: bool,
    query: String,
    /// Match the user is on; counts freely up and down, the views wrap it.
    index: isize,
    input: Entity<InputState>,
    /// The search text last copied in, so it is copied once per change.
    seed: String,
    /// Whether Enter steps, as the last render found the pane.
    can_step: bool,
    /// `find in …`, as last given to the field.
    placeholder: SharedString,
}

// ---------------------------------------------------------------- rules that touched it

/// `AppliedRule`, with what the inspector reads of the rule copied out.
#[derive(Clone, Debug)]
struct Applied {
    tool: RuleTool,
    rule_id: Option<String>,
    found: Option<Found>,
}

#[derive(Clone, Debug)]
struct Found {
    title: String,
    /// A script's `answerWithoutServer`, `runOnRequest`, `runOnResponse`.
    script: Option<(bool, bool, bool)>,
    /// An exposed port's local port.
    port: Option<u16>,
}

fn applied(flow: &FlowSummary, rules: Option<&Rules>) -> Vec<Applied> {
    applied_rules(flow, rules)
        .into_iter()
        .map(|rule| Applied {
            tool: rule.tool,
            rule_id: rule.rule_id,
            found: rule.found.map(|found| Found {
                title: rule_title(found),
                script: match found {
                    AnyRule::Script(s) => {
                        Some((s.answer_without_server, s.run_on_request, s.run_on_response))
                    }
                    _ => None,
                },
                port: match found {
                    AnyRule::Expose(p) => Some(p.local_port),
                    _ => None,
                },
            }),
        })
        .collect()
}

fn tool_name(tool: RuleTool) -> &'static str {
    match tool {
        RuleTool::Mock => "mock",
        RuleTool::Redirect => "redirect",
        RuleTool::Script => "script",
        RuleTool::Expose => "expose",
    }
}

// ---------------------------------------------------------------- rows of the tables

/// `atob`: forgiving base64, each byte one character (Latin-1), as the web view decodes.
fn atob(text: &str) -> Option<String> {
    let mut chars: Vec<u8> = text
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r'))
        .collect();
    if chars.len().is_multiple_of(4) {
        for _ in 0..2 {
            if chars.last() == Some(&b'=') {
                chars.pop();
            }
        }
    }
    if chars.len() % 4 == 1 {
        return None;
    }
    let value = |b: u8| -> Option<u32> {
        Some(match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for b in chars {
        buffer = (buffer << 6) | value(b)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(char::from(((buffer >> bits) & 0xff) as u8));
        }
    }
    Some(out)
}

/// The bytes of a base64 body (the image view).
fn base64_bytes(text: &str) -> Option<Vec<u8>> {
    atob(text).map(|latin1| latin1.chars().map(|c| c as u8).collect())
}

fn header(name: &str, value: impl Into<String>) -> Header {
    Header {
        name: name.to_string(),
        value: value.into(),
    }
}

fn auth_rows(headers: &[Header]) -> Vec<Header> {
    let Some(value) = header_value(headers, "authorization").filter(|v| !v.is_empty()) else {
        return Vec::new();
    };
    let mut words = value.split(' ');
    let scheme = words.next().unwrap_or("").to_string();
    let token = words.collect::<Vec<_>>().join(" ");
    let mut rows = vec![header("Scheme", &scheme), header("Credentials", &token)];
    // Not decodable: the raw credentials row is still shown.
    if scheme.to_lowercase() == "basic" {
        if let Some(decoded) = atob(&token) {
            let mut parts = decoded.split(':');
            let user = parts.next().unwrap_or("").to_string();
            let pass = parts.collect::<Vec<_>>().join(":");
            rows.push(header("Username", user));
            rows.push(header("Password", pass));
        }
    } else if token.split('.').count() == 3 {
        // Looks like a JWT: show its claims.
        let payload = token
            .split('.')
            .nth(1)
            .unwrap_or("")
            .replace('-', "+")
            .replace('_', "/");
        if let Some(json) =
            atob(&payload).filter(|json| serde_json::from_str::<serde_json::Value>(json).is_ok())
        {
            rows.push(header("JWT payload", pretty_json(&json)));
        }
    }
    rows
}

/// `toLocaleDateString()` as en-US writes it (PLAN.md: dates stay en-US).
fn local_date(epoch_ms: u64) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(epoch_ms as i64)
        .single()
        .map(|t| t.format("%-m/%-d/%Y").to_string())
        .unwrap_or_default()
}

fn or_dash(text: String) -> String {
    if text.is_empty() {
        "—".to_string()
    } else {
        text
    }
}

fn summary_rows(flow: &FlowDetail, applied: &[Applied]) -> Vec<Header> {
    let s = &flow.summary;
    let mut rows = vec![header("URL", &s.url)];
    // A flow that came in through an exposed port is listed under the remote URL; this
    // is what the client called.
    if let Some(requested) = &flow.requested_url {
        rows.push(header("Requested as", requested));
    }
    let status = if s.state == FlowState::Failed {
        "Failed".to_string()
    } else {
        match s.status {
            None => "Pending".to_string(),
            Some(code) => format!("{code} {}", flow.status_text.as_deref().unwrap_or(""))
                .trim()
                .to_string(),
        }
    };
    rows.extend([
        header("Method", &s.method),
        header("Status", status),
        header("Protocol", &s.http_version),
        header("Client", format!("{} ({})", s.client, s.client_addr)),
        header(
            "Came in through",
            if s.source == FlowSource::Exposed {
                "An exposed port"
            } else {
                "The proxy"
            },
        ),
        header(
            "Started",
            format!(
                "{} {}",
                local_date(s.started_at),
                format_clock_local(s.started_at)
            ),
        ),
        header("Duration", or_dash(format_duration(s.duration_ms))),
        header("Request size", format_bytes(Some(s.request_size))),
        header("Response size", or_dash(format_bytes(s.response_size))),
    ]);
    if let Some(upstream) = &flow.upstream_url {
        rows.push(header("Sent to", upstream));
    }
    if !applied.is_empty() {
        let names: Vec<String> = applied
            .iter()
            .map(|rule| match &rule.found {
                Some(found) => format!("{} {}", tool_name(rule.tool), found.title),
                None => tool_name(rule.tool).to_string(),
            })
            .collect();
        rows.push(header("Rules", names.join("\n")));
    }
    if let Some(error) = &s.error {
        rows.push(header("Error", error));
    }
    rows
}

/// `body · json` once the body is known to hold something.
fn body_label(body: Option<&BodyData>, content_type: Option<&str>) -> String {
    match body {
        Some(body) if body.size > 0 => match &body.text {
            None => "body · binary".to_string(),
            Some(text) => format!(
                "body · {}",
                language_label(language_for(content_type, Some(text)))
            ),
        },
        _ => "body".to_string(),
    }
}

/// The language as `BodyLanguage` is written in format.ts.
fn language_label(language: BodyLanguage) -> &'static str {
    match language {
        BodyLanguage::Json => "json",
        BodyLanguage::Xml => "xml",
        BodyLanguage::Html => "html",
        BodyLanguage::Javascript => "javascript",
        BodyLanguage::Css => "css",
        BodyLanguage::Http => "http",
        BodyLanguage::Text => "text",
    }
}

/// How a body will be shown, which decides whether and how it can be searched.
fn body_find_mode(body: Option<&BodyData>) -> FindMode {
    match body {
        Some(body) if body.size > 0 && body.text.is_some() => FindMode::Step,
        _ => FindMode::None,
    }
}

/// The media type of a content type, lower-cased, without its parameters.
fn media_type(content_type: Option<&str>) -> String {
    content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

/// The text views of a flow, made once per flow and kept while it is shown.
#[derive(Default)]
struct Texts {
    raw_request: Option<String>,
    raw_response: Option<String>,
    request_body: Option<(String, BodyLanguage)>,
    response_body: Option<(String, BodyLanguage)>,
    response_image: Option<Option<Arc<Image>>>,
    request_image: Option<Option<Arc<Image>>>,
}

fn pretty(body: Option<&BodyData>, content_type: Option<&str>) -> (String, BodyLanguage) {
    let text = body.and_then(|b| b.text.as_deref());
    let language = language_for(content_type, text);
    (
        text.filter(|t| !t.is_empty())
            .map(|t| pretty_body(t, language))
            .unwrap_or_default(),
        language,
    )
}

fn image_of(body: Option<&BodyData>, content_type: Option<&str>) -> Option<Arc<Image>> {
    let kind = media_type(content_type);
    let format = ImageFormat::from_mime_type(&kind)?;
    let bytes = base64_bytes(body?.base64.as_deref()?)?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

// ---------------------------------------------------------------- the inspector

pub struct Inspector {
    app: Entity<AppModel>,
    ui: Entity<Ui>,
    flows: Entity<Flows>,
    devices: Entity<Devices>,
    /// Beside the table (stacked, one pane) or below it (two panes).
    stacked: bool,
    /// The flow asked for and its summary's stamp (`state:status:responseSize`); the
    /// detail is loaded again when either changes, as when the answer arrives.
    shown: Option<u64>,
    stamp: Option<(FlowState, Option<u16>, Option<u64>)>,
    detail: Option<Rc<FlowDetail>>,
    texts: Texts,
    loading: Option<Task<()>>,
    /// The tab shown in one column, and the left pane's tab when there are two.
    tab: TopTab,
    left_tab: TopTab,
    parts: Parts,
    finds: [PaneFind; 2],
    codes: [Entity<CodeView>; 2],
    tree: Entity<JsonTree>,
    pane_focus: [FocusHandle; 2],
    panes: Entity<SplitterState>,
    /// The width of the one-line header below the table (its `@container`).
    line_width: Pixels,
    searched: Option<TextField>,
    /// A flow is shown after none was: the find row's search is followed on the next
    /// render, which has the window the find fields need.
    follow_pending: bool,
    /// Whether this render shows the JSON tree; one that is not shown is unmounted in
    /// the web UI, so it starts over when shown again.
    tree_shown: bool,
    /// The window's own focus, where the keyboard goes when a focused field goes away.
    window_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Inspector {
    /// The inspector for the frame, for the layout it is shown in. It lives while the
    /// frame shows it, as the React component is mounted while it is.
    /// `window_focus` is the window's own focus (the frame's), where the keyboard goes
    /// when a focused field goes away.
    #[allow(clippy::too_many_arguments)]
    pub fn view(
        app: &Entity<AppModel>,
        flows: &Entity<Flows>,
        ui: &Entity<Ui>,
        devices: &Entity<Devices>,
        window_focus: &FocusHandle,
        layout: DetailLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let (app, flows, ui, devices) = (app.clone(), flows.clone(), ui.clone(), devices.clone());
        let window_focus = window_focus.clone();
        let key = match layout {
            DetailLayout::Bottom => "inspector-bottom",
            _ => "inspector-right",
        };
        window.use_keyed_state(key, cx, move |window, cx| {
            Inspector::new(app, flows, ui, devices, window_focus, layout, window, cx)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        ui: Entity<Ui>,
        devices: Entity<Devices>,
        window_focus: FocusHandle,
        layout: DetailLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = |window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                CodeView::new(
                    CodeViewOptions {
                        owns_find: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
        };
        let codes = [code(window, cx), code(window, cx)];
        let find = |window: &mut Window, cx: &mut Context<Self>| PaneFind {
            open: false,
            query: String::new(),
            index: 0,
            input: cx.new(|cx| InputState::new(window, cx)),
            seed: String::new(),
            can_step: false,
            placeholder: SharedString::default(),
        };
        let finds = [find(window, cx), find(window, cx)];
        let mut subscriptions = vec![
            cx.observe(&flows, |this, _, cx| this.sync_detail(cx)),
            cx.observe_in(&ui, window, |this, _, window, cx| {
                this.sync_detail(cx);
                this.follow_search(window, cx);
                cx.notify();
            }),
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&devices, |_, _, cx| cx.notify()),
        ];
        for pane in [Pane::Request, Pane::Response] {
            let at = pane.at();
            subscriptions.push(cx.subscribe_in(
                &finds[at].input,
                window,
                move |this, input, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value().to_string();
                        let find = &mut this.finds[at];
                        if find.query != query {
                            find.query = query;
                            find.index = 0;
                            this.apply_find(pane, cx);
                        }
                    }
                    InputEvent::PressEnter { shift, .. } if this.finds[at].can_step => {
                        this.step(pane, if *shift { -1 } else { 1 }, cx);
                    }
                    _ => {}
                },
            ));
            subscriptions.push(cx.observe(&codes[at], |_, _, cx| cx.notify()));
        }
        let panes = cx.new(|cx| {
            SplitterState::new(
                SplitterOptions::new(Direction::Row, Fixed::First, 520., "inspector-panes")
                    .min(240.)
                    .min_other(240.),
                cx,
            )
        });
        let mut inspector = Self {
            app,
            ui,
            flows,
            devices,
            stacked: layout != DetailLayout::Bottom,
            shown: None,
            stamp: None,
            detail: None,
            texts: Texts::default(),
            loading: None,
            tab: TopTab::Response,
            left_tab: TopTab::Request,
            parts: Parts::default(),
            finds,
            codes,
            tree: cx.new(|_| JsonTree::new()),
            pane_focus: [cx.focus_handle(), cx.focus_handle()],
            panes,
            line_width: px(0.),
            searched: None,
            follow_pending: false,
            tree_shown: false,
            window_focus,
            _subscriptions: subscriptions,
        };
        inspector.sync_detail(cx);
        inspector.follow_search(window, cx);
        inspector
    }

    // ------------------------------------------------------------ the flow

    /// `useFlowDetail`: loads the full flow when the focused row or its summary changes.
    fn sync_detail(&mut self, cx: &mut Context<Self>) {
        let id = self.ui.read(cx).focused_id;
        let stamp = id.and_then(|id| {
            self.flows
                .read(cx)
                .by_id
                .get(&id)
                .map(|flow| (flow.state, flow.status, flow.response_size))
        });
        if id == self.shown && stamp == self.stamp {
            return;
        }
        let flow_changed = id != self.shown;
        self.shown = id;
        self.stamp = stamp;
        if flow_changed {
            // The find position restarts when another flow is shown.
            for pane in [Pane::Request, Pane::Response] {
                if self.finds[pane.at()].index != 0 {
                    self.finds[pane.at()].index = 0;
                    self.apply_find(pane, cx);
                }
            }
        }
        // Null for a trace line too: lines share the flows' id sequence, and have their
        // own screen.
        let (Some(id), Some(_)) = (id, stamp) else {
            self.loading = None;
            self.set_detail(None, cx);
            return;
        };
        #[cfg(test)]
        if let Some(details) = cx.try_global::<TestDetails>() {
            let detail = details.0.get_flow(id);
            self.set_detail(detail, cx);
            return;
        }
        let host = bridge::host(cx);
        let core = host.core.clone();
        let mock = host.mock.clone();
        // While the next flow loads, the previous one stays visible to avoid a flash of
        // the empty state.
        self.loading = Some(cx.spawn(async move |this, cx| {
            let detail = bridge::run(async move {
                match mock {
                    Some(mock) => mock.get_flow(id),
                    None => core.engine.store().detail(id),
                }
            })
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |this, cx| this.set_detail(detail, cx));
        }));
    }

    fn set_detail(&mut self, detail: Option<FlowDetail>, cx: &mut Context<Self>) {
        if detail.is_none() && self.detail.is_some() {
            // The flow's own view goes away with it: what was chosen in it starts over.
            self.tab = TopTab::Response;
            self.left_tab = TopTab::Request;
            self.parts = Parts::default();
            for pane in [Pane::Request, Pane::Response] {
                let find = &mut self.finds[pane.at()];
                find.open = false;
                find.query.clear();
                find.index = 0;
                find.seed.clear();
                self.apply_find(pane, cx);
            }
            self.searched = None;
        }
        // The flow's view mounts with the first flow: the search is followed then.
        self.follow_pending = self.detail.is_none() && detail.is_some();
        self.detail = detail.map(Rc::new);
        self.texts = Texts::default();
        cx.notify();
    }

    /// A search inside headers or bodies names where its hits are: show that part, where
    /// the pane's find box (seeded with the same text) has them marked.
    fn follow_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail.is_none() {
            return;
        }
        let text = {
            let ui = self.ui.read(cx);
            active_text_filter(&ui.filter, ui.find_open)
        };
        for pane in [Pane::Request, Pane::Response] {
            let seed = if text.enabled && pane.seeded_by(text.field) {
                text.text.trim().to_string()
            } else {
                String::new()
            };
            let at = pane.at();
            if seed == self.finds[at].seed {
                continue;
            }
            self.finds[at].seed = seed.clone();
            if seed.is_empty() {
                continue;
            }
            let find = &mut self.finds[at];
            find.query = seed.clone();
            find.index = 0;
            find.open = true;
            find.input
                .update(cx, |input, cx| input.set_value(seed, window, cx));
            self.apply_find(pane, cx);
        }
        let searched = (text.enabled && !text.text.trim().is_empty()).then_some(text.field);
        if searched != self.searched {
            self.searched = searched;
            match searched {
                Some(field @ (TextField::RequestHeader | TextField::RequestBody)) => {
                    self.tab = TopTab::Request;
                    self.left_tab = TopTab::Request;
                    self.parts.request = if field == TextField::RequestHeader {
                        RequestPart::Headers
                    } else {
                        RequestPart::Body
                    };
                }
                Some(field @ (TextField::ResponseHeader | TextField::ResponseBody)) => {
                    self.tab = TopTab::Response;
                    self.parts.response = if field == TextField::ResponseHeader {
                        ResponsePart::Headers
                    } else {
                        ResponsePart::Body
                    };
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ find

    /// Hands a pane's find box to its code view.
    fn apply_find(&mut self, pane: Pane, cx: &mut Context<Self>) {
        let find = &self.finds[pane.at()];
        let wanted = find.open.then(|| (find.query.clone(), find.index));
        self.codes[pane.at()].update(cx, |code, cx| {
            code.set_find(wanted.as_ref().map(|(q, i)| (q.as_str(), *i)), cx)
        });
        cx.notify();
    }

    fn step(&mut self, pane: Pane, delta: isize, cx: &mut Context<Self>) {
        self.finds[pane.at()].index += delta;
        self.apply_find(pane, cx);
    }

    /// Opens the pane's find box and puts the keyboard in it, its text selected.
    fn focus_find(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        let find = &mut self.finds[pane.at()];
        find.open = true;
        let input = find.input.clone();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.apply_find(pane, cx);
    }

    fn close_find(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        let find = &mut self.finds[pane.at()];
        let had_focus = find.input.focus_handle(cx).is_focused(window);
        find.open = false;
        find.query.clear();
        find.index = 0;
        find.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.apply_find(pane, cx);
        // The field goes away with the keyboard in it, which falls to the window, as
        // the web view's does to the page: the next ⌘F is the find row's.
        if had_focus {
            window.focus(&self.window_focus, cx);
        }
    }

    /// The pane whose find box is shown with `tab` in one column.
    fn pane_of(&self, tab: TopTab) -> Pane {
        if tab == TopTab::Response {
            Pane::Response
        } else {
            Pane::Request
        }
    }

    fn choose_tab(&mut self, next: TopTab, cx: &mut Context<Self>) {
        self.tab = next;
        if next != TopTab::Response {
            self.left_tab = next;
        }
        cx.notify();
    }

    fn choose_part(&mut self, part: Part, cx: &mut Context<Self>) {
        match part {
            Part::Request(p) => self.parts.request = p,
            Part::Response(p) => self.parts.response = p,
            Part::Cookies(p) => self.parts.cookies = p,
        }
        cx.notify();
    }

    // ------------------------------------------------------------ what a tab shows

    fn code(
        &mut self,
        pane: Pane,
        text: &str,
        language: BodyLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let code = self.codes[pane.at()].clone();
        code.update(cx, |code, cx| code.set_content(text, language, window, cx));
        code.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn body_view(
        &mut self,
        pane: Pane,
        body: Option<&BodyData>,
        content_type: Option<&str>,
        empty: &str,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(body) = body.filter(|b| b.size > 0) else {
            return empty_state(t, empty.to_string()).into_any_element();
        };
        let kind = media_type(content_type);
        let image = (body.base64.is_some() && kind.starts_with("image/"))
            .then(|| {
                let slot = match pane {
                    Pane::Request => &mut self.texts.request_image,
                    Pane::Response => &mut self.texts.response_image,
                };
                slot.get_or_insert_with(|| image_of(Some(body), content_type))
                    .clone()
            })
            .flatten();
        // An image gpui cannot draw (AVIF, HEIC) is shown as binary data.
        if let Some(image) = image {
            // The checkerboard shows through a transparent image.
            return div()
                .flex()
                .flex_col()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .p(px(16.))
                .child(
                    div()
                        .id("body-image")
                        .role(gpui::Role::Image)
                        .aria_label("The body, as an image")
                        .rounded(px(5.))
                        .border_1()
                        .border_color(t.line)
                        .bg(t.raised)
                        .max_w_full()
                        .max_h_full()
                        .overflow_hidden()
                        .child(
                            div()
                                .bg(gpui::checkerboard(t.raised_active, 8.))
                                .child(img(image).max_w_full().max_h_full()),
                        ),
                )
                .child(
                    div()
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child(format!("{kind} · {}", format_bytes(Some(body.size)))),
                )
                .into_any_element();
        }
        if body.text.is_none() {
            let kind = if kind.is_empty() {
                "unknown type".to_string()
            } else {
                kind
            };
            return empty_state(
                t,
                format!("Binary data · {kind} · {}", format_bytes(Some(body.size))),
            )
            .into_any_element();
        }
        let (text, language) = {
            let slot = match pane {
                Pane::Request => &mut self.texts.request_body,
                Pane::Response => &mut self.texts.response_body,
            };
            slot.get_or_insert_with(|| pretty(Some(body), content_type))
                .clone()
        };
        let truncated = body.truncated;
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .when(truncated, |this| {
                this.child(
                    div()
                        .flex_none()
                        .px(px(16.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .text_color(t.warn)
                        .child("The body was larger than the capture limit and is cut here."),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.code(pane, &text, language, window, cx)),
            )
            .into_any_element()
    }

    /// What `tab` shows in `pane`: the row of parts, the content, how it is searched and
    /// its count of matches.
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        pane: Pane,
        tab: TopTab,
        flow: &FlowDetail,
        applied: &[Applied],
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Shown {
        let query = self.finds[pane.at()].query.clone();
        let table = |id: &'static str, rows: &[Header], empty: &str| {
            (
                key_value_table(id, rows, empty, &query, t),
                visible(rows, &query).1,
            )
        };
        let s = &flow.summary;
        match tab {
            TopTab::Summary => {
                let (content, count) =
                    table("summary", &summary_rows(flow, applied), "Nothing to show");
                Shown::new(content, FindMode::Filter, "summary", count)
            }
            TopTab::Auth => {
                let (content, count) = table(
                    "auth",
                    &auth_rows(&flow.request_headers),
                    "No Authorization header",
                );
                Shown::new(content, FindMode::Filter, "auth", count)
            }
            TopTab::Cookies => {
                let sent = parse_cookies(&flow.request_headers, CookieKind::Request);
                let set = parse_cookies(&flow.response_headers, CookieKind::Response);
                let (content, count) = match self.parts.cookies {
                    CookiePart::Sent => table("cookies-sent", &sent, "No cookies sent"),
                    CookiePart::Set => table("cookies-set", &set, "The answer set no cookies"),
                };
                Shown::new(content, FindMode::Filter, "cookies", count).parts(
                    vec![
                        (
                            Part::Cookies(CookiePart::Sent),
                            format!("sent {}", sent.len()),
                        ),
                        (Part::Cookies(CookiePart::Set), format!("set {}", set.len())),
                    ],
                    Part::Cookies(self.parts.cookies),
                )
            }
            TopTab::Request => {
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
                let part = self.parts.request;
                let (content, mode, count) = match part {
                    RequestPart::Headers => {
                        let (c, n) = table(
                            "request-headers",
                            &flow.request_headers,
                            "No request headers",
                        );
                        (c, FindMode::Filter, n)
                    }
                    RequestPart::Query => {
                        let (c, n) = table("query", &query_rows, "No query parameters");
                        (c, FindMode::Filter, n)
                    }
                    RequestPart::Raw => {
                        let text = self
                            .texts
                            .raw_request
                            .get_or_insert_with(|| raw_request(flow))
                            .clone();
                        let c = self.code(pane, &text, BodyLanguage::Http, window, cx);
                        (c, FindMode::Step, self.code_count(pane, cx))
                    }
                    RequestPart::Body => match &form {
                        Some(form) => {
                            let (c, n) = table("form", &parse_form(form), "Empty form");
                            (c, FindMode::Filter, n)
                        }
                        None => {
                            let mode = body_find_mode(flow.request_body.as_ref());
                            let c = self.body_view(
                                pane,
                                flow.request_body.as_ref(),
                                content_type,
                                "This request has no body",
                                t,
                                window,
                                cx,
                            );
                            (c, mode, self.code_count(pane, cx))
                        }
                    },
                };
                let what = match part {
                    RequestPart::Headers => "headers",
                    RequestPart::Query => "query",
                    RequestPart::Body => "body",
                    RequestPart::Raw => "raw",
                };
                Shown::new(content, mode, what, count).parts(
                    vec![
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
                    ],
                    Part::Request(part),
                )
            }
            TopTab::Response => {
                let part = self.parts.response;
                let content_type = s.response_content_type.as_deref();
                let (content, mode, count) = if s.state == FlowState::Failed {
                    let error = s.error.as_deref().unwrap_or("unknown error");
                    (
                        empty_state(t, format!("The flow failed: {error}")).into_any_element(),
                        FindMode::None,
                        0,
                    )
                } else if s.status.is_none() {
                    (
                        empty_state(t, "Waiting for the answer…").into_any_element(),
                        FindMode::None,
                        0,
                    )
                } else {
                    match part {
                        ResponsePart::Headers => {
                            let (c, n) = table(
                                "response-headers",
                                &flow.response_headers,
                                "No response headers",
                            );
                            (c, FindMode::Filter, n)
                        }
                        ResponsePart::Body => {
                            let mode = body_find_mode(flow.response_body.as_ref());
                            let c = self.body_view(
                                pane,
                                flow.response_body.as_ref(),
                                content_type,
                                "This response has no body",
                                t,
                                window,
                                cx,
                            );
                            (c, mode, self.code_count(pane, cx))
                        }
                        ResponsePart::Raw => {
                            let text = self
                                .texts
                                .raw_response
                                .get_or_insert_with(|| raw_response(flow))
                                .clone();
                            let c = self.code(pane, &text, BodyLanguage::Http, window, cx);
                            (c, FindMode::Step, self.code_count(pane, cx))
                        }
                        ResponsePart::Tree => {
                            let text = flow
                                .response_body
                                .as_ref()
                                .and_then(|b| b.text.as_deref())
                                .filter(|text| !text.is_empty());
                            let content = match text {
                                Some(text) => {
                                    self.tree_shown = true;
                                    self.tree.update(cx, |tree, cx| tree.set_text(text, cx));
                                    self.tree.clone().into_any_element()
                                }
                                None => empty_state(t, "No JSON body").into_any_element(),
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
                Shown::new(content, mode, what, count).parts(
                    vec![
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
                    ],
                    Part::Response(part),
                )
            }
        }
    }

    fn code_count(&self, pane: Pane, cx: &App) -> usize {
        self.codes[pane.at()].read(cx).match_count()
    }

    // ------------------------------------------------------------ the pieces

    /// Closed, a line that says what it would search; open, the box with its count and
    /// steps.
    #[allow(clippy::too_many_arguments)]
    fn find_box(
        &mut self,
        pane: Pane,
        mode: FindMode,
        what: &str,
        count: usize,
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = pane.at();
        let can_step = mode == FindMode::Step && count > 0;
        self.finds[at].can_step = can_step;
        let find = &self.finds[at];
        if !find.open {
            return stop(
                div()
                    .id(("find-closed", at))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .hover(|s| s.text_color(t.fg))
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .focus_visible(|s| s.shadow(crate::widgets::focus_ring(t)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.focus_find(pane, window, cx)),
                    )
                    .child(format!("find in {what}"))
                    .child(kbd("⌘F")),
            )
            .into_any_element();
        }

        let mut status = String::new();
        if mode == FindMode::None {
            status = "not searchable".to_string();
        } else if !find.query.is_empty() {
            let total = if count >= MAX_FIND_MATCHES {
                format!("{MAX_FIND_MATCHES}+")
            } else {
                count.to_string()
            };
            let current = if count > 0 {
                find.index.rem_euclid(count as isize) + 1
            } else {
                0
            };
            status = if mode == FindMode::Step {
                format!("{current}/{total}")
            } else {
                total
            };
        }
        let failing = !find.query.is_empty() && count == 0 && mode != FindMode::None;
        let placeholder: SharedString = format!("find in {what}").into();
        let input = find.input.clone();
        if find.placeholder != placeholder {
            input.update(cx, |input, cx| {
                input.set_placeholder(placeholder.clone(), window, cx)
            });
            self.finds[at].placeholder = placeholder;
        }
        let focused = input.focus_handle(cx).contains_focused(window, cx);
        let step =
            |delta: isize| cx.listener(move |this: &mut Self, _, _, cx| this.step(pane, delta, cx));
        // `flex h-6 items-center gap-1 rounded-[5px] border border-strong bg-field
        // pr-0.5 pl-2 focus-within:border-wire`
        div()
            .flex()
            .flex_none()
            .h(px(24.))
            .items_center()
            .gap(px(4.))
            .rounded(px(5.))
            .border_1()
            .border_color(if focused { t.wire } else { t.strong })
            .bg(t.field)
            .pr(px(2.))
            .pl(px(8.))
            .child(
                // Escape in the field closes the box (and goes no further); on the box's
                // buttons it is the window's, as the TSX handles it in the input only.
                div()
                    .on_action(cx.listener(move |this, _: &Back, window, cx| {
                        this.close_find(pane, window, cx)
                    }))
                    .w(px(110.))
                    .min_w_0()
                    .child(reveal(
                        &input.focus_handle(cx),
                        Input::new(&input)
                            .appearance(false)
                            .bordered(false)
                            .aria_label(format!("Find in {what}"))
                            .p(px(0.))
                            .h(px(20.))
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(t.fg),
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(assets::MONO)
                    .text_size(px(10.))
                    .text_color(if failing { t.err } else { t.faint })
                    .child(status),
            )
            .child(
                icon_button(
                    ("find-previous", at),
                    "chevron-up",
                    px(13.),
                    "Previous match (⇧↩)",
                )
                .disabled(!can_step)
                .size(px(20.))
                .on_click(step(-1)),
            )
            .child(
                icon_button(("find-next", at), "chevron-down", px(13.), "Next match (↩)")
                    .disabled(!can_step)
                    .size(px(20.))
                    .on_click(step(1)),
            )
            .child(
                icon_button(("find-close", at), "x", px(12.), "Close find (Esc)")
                    .size(px(20.))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.close_find(pane, window, cx)),
                    ),
            )
            .into_any_element()
    }

    /// A row of tabs, the parts of the chosen one with the find box, and what the part
    /// holds.
    #[allow(clippy::too_many_arguments)]
    fn pane(
        &mut self,
        pane: Pane,
        choices: &[TopTab],
        tab: TopTab,
        flow: &FlowDetail,
        applied: &[Applied],
        t: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self.show(pane, tab, flow, applied, t, window, cx);
        let find_box = self.find_box(pane, shown.mode, shown.what, shown.count, t, window, cx);
        let this = cx.entity().downgrade();
        let top = tabs(
            ("inspector-tabs", pane.at()),
            TOP_TABS
                .iter()
                .filter(|(id, _)| choices.contains(id))
                .map(|(id, label)| (*id, SharedString::from(*label)))
                .collect(),
            tab,
        )
        .variant(TabsVariant::Underline)
        .arrows(true)
        .label("Sections of the flow")
        .on_change({
            let this = this.clone();
            move |next, _, cx| {
                let _ = this.update(cx, |this, cx| this.choose_tab(*next, cx));
            }
        });
        let parts = shown.parts.map(|(choices, part)| {
            tabs(
                ("inspector-parts", pane.at()),
                choices
                    .into_iter()
                    .map(|(id, label)| (id, SharedString::from(label)))
                    .collect(),
                part,
            )
            .arrows(true)
            .label(format!("Parts of {}", tab_id(tab)))
            .on_change(move |next, _, cx| {
                let _ = this.update(cx, |this, cx| this.choose_part(*next, cx));
            })
        });
        let focus = self.pane_focus[pane.at()].clone();
        // A click anywhere in the pane gives it the keyboard, so ⌘F finds in it.
        div()
            .id(("inspector-pane", pane.at()))
            .key_context(CODE_VIEW)
            .track_focus(&focus)
            .on_action(cx.listener(move |this, _: &FindInPane, window, cx| {
                this.focus_find(pane, window, cx)
            }))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                if !focus.contains_focused(window, cx) {
                    window.focus(&focus, cx);
                }
            })
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(t.panel)
            .child(
                // `overflow-x-auto`: a narrow pane scrolls its tabs.
                div()
                    .id(("inspector-tab-row", pane.at()))
                    .flex()
                    .flex_none()
                    .overflow_x_scroll()
                    .border_b_1()
                    .border_color(t.line)
                    .px(px(16.))
                    .child(top.flex_none()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .h(px(36.))
                            .items_center()
                            .gap(px(14.))
                            .px(px(16.))
                            .child(
                                div()
                                    .id(("inspector-part-row", pane.at()))
                                    .flex()
                                    .min_w_0()
                                    .flex_1()
                                    .overflow_x_scroll()
                                    .children(parts.map(|parts| parts.flex_none())),
                            )
                            .child(find_box),
                    )
                    .child(div().flex_1().min_h_0().child(shown.content)),
            )
            .into_any_element()
    }

    /// The flow's id, method, status and the tags of the rules that touched it.
    fn identity(&self, flow: &FlowSummary, applied: &[Applied], t: &Tokens) -> impl IntoElement {
        let status = if flow.state == FlowState::Failed {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.err)
                .child("ERR")
        } else {
            let look = status_color(flow.status, t);
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(look.color)
                .child(
                    flow.status
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "…".to_string()),
                )
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .font_family(assets::MONO)
            .text_size(px(12.))
            .child(div().text_color(t.faint).child(format!("#{}", flow.id)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(flow.method.clone()),
            )
            .child(status)
            .children(applied.iter().map(|rule| tag(tool_name(rule.tool))))
    }

    /// `12:04:11.208 · 167 ms · 4.4 KB · from 192.168.1.44 (Pixel 8)`
    fn meta(&self, flow: &FlowSummary, cx: &App) -> String {
        let device = self.devices.read(cx).list.as_ref().and_then(|list| {
            list.devices
                .iter()
                .find(|d| d.ip.to_string() == flow.client)
                .map(|d| d.name.clone())
                .filter(|name| !name.is_empty())
        });
        let mut parts = vec![format_clock_local(flow.started_at)];
        if flow.state == FlowState::Pending {
            parts.push("pending".to_string());
        } else {
            parts.push(format_duration(flow.duration_ms));
            parts.push(format_bytes(flow.response_size));
        }
        parts.push(match device {
            Some(device) => format!("from {} ({device})", flow.client),
            None => format!("from {}", flow.client),
        });
        parts.retain(|part| !part.is_empty());
        parts.join(" · ")
    }
}

/// What a tab shows in a pane.
struct Shown {
    parts: Option<(Vec<(Part, String)>, Part)>,
    content: AnyElement,
    mode: FindMode,
    /// What the find box searches, for its label.
    what: &'static str,
    count: usize,
}

impl Shown {
    fn new(content: AnyElement, mode: FindMode, what: &'static str, count: usize) -> Self {
        Self {
            parts: None,
            content,
            mode,
            what,
            count,
        }
    }

    fn parts(mut self, choices: Vec<(Part, String)>, part: Part) -> Self {
        self.parts = Some((choices, part));
        self
    }
}

fn tab_id(tab: TopTab) -> &'static str {
    match tab {
        TopTab::Summary => "summary",
        TopTab::Request => "request",
        TopTab::Response => "response",
        TopTab::Cookies => "cookies",
        TopTab::Auth => "auth",
    }
}

// ---------------------------------------------------------------- above the tabs

/// A piece of a banner's sentence.
enum Words {
    Plain(String),
    /// A rule's name, in the weight and colour of something Proxyboy did.
    Rule(String),
    /// An address, in mono.
    Address(String),
}

/// One sentence on what a rule did to the flow. A rule deleted since is named by its
/// tool only.
fn banner_words(flow: &FlowDetail, rule: &Applied) -> Vec<Words> {
    use Words::*;
    let plain = |text: &str| Plain(text.to_string());
    let name = rule.found.as_ref().map(|found| Rule(found.title.clone()));
    match rule.tool {
        RuleTool::Mock => match name {
            Some(name) => vec![plain("Answered by the mock "), name, plain(".")],
            None => vec![plain("Answered by a mock.")],
        },
        RuleTool::Redirect => {
            let to = match &flow.upstream_url {
                Some(url) => Address(url.clone()),
                None => plain("the same address"),
            };
            match name {
                Some(name) => vec![
                    plain("Sent to "),
                    to,
                    plain(" by the redirect "),
                    name,
                    plain("."),
                ],
                None => vec![plain("Sent to "), to, plain(" by a redirect.")],
            }
        }
        RuleTool::Script => {
            let (Some(name), Some((answer, out, back))) =
                (name, rule.found.as_ref().and_then(|found| found.script))
            else {
                return vec![plain("Changed by a script.")];
            };
            if answer {
                return vec![plain("Answered by "), name, plain(" without the server.")];
            }
            let when = if out && back {
                "on the way out and on the way back"
            } else if out {
                "on the way out"
            } else {
                "on the way back"
            };
            vec![
                plain("Changed by the script "),
                name,
                Plain(format!(" {when}.")),
            ]
        }
        RuleTool::Expose => {
            let port = rule.found.as_ref().and_then(|found| found.port);
            let mut words = match port {
                Some(port) => vec![plain("Came in through port "), Rule(format!(":{port}"))],
                None => vec![plain("Came in through an exposed port")],
            };
            if let Some(asked) = &flow.requested_url {
                words.push(plain(", as "));
                words.push(Address(asked.clone()));
            }
            words.push(plain("."));
            words
        }
    }
}

fn banner_text(words: Vec<Words>, t: &Tokens) -> StyledText {
    let mut text = String::new();
    let mut runs = Vec::new();
    for word in words {
        let (piece, family, weight, color) = match word {
            Words::Plain(piece) => (piece, assets::SANS, FontWeight::NORMAL, t.fg),
            Words::Rule(piece) => (piece, assets::MONO, FontWeight::SEMIBOLD, t.signal_fg),
            Words::Address(piece) => (piece, assets::MONO, FontWeight::NORMAL, t.fg),
        };
        let mut run_font = font(family);
        run_font.weight = weight;
        runs.push(TextRun {
            len: piece.len(),
            font: run_font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
        text.push_str(&piece);
    }
    StyledText::new(text).with_runs(runs)
}

/// `flex h-[26px] items-center gap-[7px] rounded-[5px] border border-strong bg-raised
/// px-[9px] font-mono text-[11px] hover:bg-raised-hover active:bg-raised-active`
fn action(
    id: &'static str,
    verb: &'static str,
    what: Option<&'static str>,
    t: &Tokens,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    stop(
        div()
            .id(id)
            .flex()
            .flex_none()
            .h(px(26.))
            .items_center()
            .gap(px(7.))
            .rounded(px(5.))
            .border_1()
            .border_color(t.strong)
            .bg(t.raised)
            .px(px(9.))
            .font_family(assets::MONO)
            .text_size(px(11.))
            .cursor_pointer()
            .hover(|s| s.bg(t.raised_hover))
            .active(|s| s.bg(t.raised_active))
            .focus_visible(|s| s.shadow(crate::widgets::focus_ring(t)))
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                window.prevent_default()
            })
            .on_click(move |_, window, cx| on_click(window, cx))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(verb))
            .children(what.map(|what| div().text_color(t.faint).child(what))),
    )
}

impl Inspector {
    fn banners(&self, flow: &FlowDetail, applied: &[Applied], t: &Tokens) -> Vec<AnyElement> {
        applied
            .iter()
            .enumerate()
            .map(|(i, rule)| {
                let open = rule.found.is_some().then(|| {
                    let (ui, tool, rule_id) = (self.ui.clone(), rule.tool, rule.rule_id.clone());
                    button(("open-rule", i))
                        .variant(ButtonVariant::Signal)
                        .size(ButtonSize::Sm)
                        .rounded(px(4.))
                        .on_click(move |_, _, cx| open_tool(tool, rule_id.clone(), &ui, cx))
                        .child("Open rule")
                });
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(t.line)
                    .bg(t.signal_bg)
                    .px(px(16.))
                    .py(px(9.))
                    .text_size(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex_basis(px(220.))
                            .child(banner_text(banner_words(flow, rule), t)),
                    )
                    .children(open)
                    .into_any_element()
            })
            .collect()
    }

    /// What can be done with the flow. A tool that already touched it opens the rule
    /// that did.
    fn actions(&self, flow: &FlowDetail, applied: &[Applied], t: &Tokens) -> Vec<AnyElement> {
        let rule_of = |tool: RuleTool| {
            applied
                .iter()
                .find(|rule| rule.tool == tool && rule.found.is_some())
                .map(|rule| rule.rule_id.clone())
        };
        let summary = Rc::new(flow.summary.clone());
        let verb = |id: &'static str,
                    tool: RuleTool,
                    fresh: Option<&'static str>,
                    make: fn(&FlowSummary, &Entity<Ui>, &mut App)| {
            let rule = rule_of(tool);
            let what = if rule.is_some() {
                Some("edit rule")
            } else {
                fresh
            };
            let (ui, summary) = (self.ui.clone(), summary.clone());
            action(id, tool_name(tool), what, t, move |_, cx| match &rule {
                Some(rule_id) => open_tool(tool, rule_id.clone(), &ui, cx),
                None => make(&summary, &ui, cx),
            })
            .into_any_element()
        };
        let ui = self.ui.clone();
        let id = flow.summary.id;
        vec![
            verb(
                "action-mock",
                RuleTool::Mock,
                Some("this answer"),
                mock_from_flow,
            ),
            verb(
                "action-redirect",
                RuleTool::Redirect,
                Some("this host"),
                redirect_from_flow,
            ),
            verb("action-script", RuleTool::Script, None, script_from_flow),
            action("action-diff", "diff", Some("with…"), t, move |_, cx| {
                diff_with(id, &ui, cx)
            })
            .into_any_element(),
        ]
    }

    /// Puts the inspector away; choosing a row brings it back.
    fn close_inspector(&self) -> impl IntoElement + Styled {
        let ui = self.ui.clone();
        icon_button("close-inspector", "x", px(14.), "Close the inspector")
            .size(px(24.))
            .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.close_detail(cx)))
    }

    /// Beside the table: the flow's identity, its whole URL, and a line of facts.
    fn header(&self, flow: &FlowDetail, applied: &[Applied], t: &Tokens, cx: &App) -> AnyElement {
        let s = &flow.summary;
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .border_b_1()
            .border_color(t.line)
            .px(px(16.))
            .py(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .child(self.identity(s, applied, t)),
                    )
                    // Pulled up and right so the button's box does not make the row
                    // taller or sit in from the edge.
                    .child(self.close_inspector().my(px(-4.)).mr(px(-6.))),
            )
            .child(
                div()
                    .id("inspector-url")
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .font_family(assets::MONO)
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        SelectableText::new("inspector-url-text", s.url.clone())
                            .selection_color(t.wire_bg),
                    ),
            )
            .child(
                div()
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(self.meta(s, cx)),
            )
            .children(s.error.as_ref().map(|error| {
                div()
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.err)
                    .child(
                        SelectableText::new("inspector-error-text", error.clone())
                            .selection_color(t.wire_bg),
                    )
            }))
            .into_any_element()
    }

    /// Below the table there is width to spare and little height: the same, on one line.
    fn header_line(
        &self,
        flow: &FlowDetail,
        applied: &[Applied],
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &flow.summary;
        let title = match &s.error {
            Some(error) => format!("{}\n{error}", s.url),
            None => s.url.clone(),
        };
        let entity = cx.entity().downgrade();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .border_b_1()
            .border_color(t.line)
            .px(px(16.))
            .py(px(8.))
            .on_prepaint(move |bounds, _, cx| {
                let _ = entity.update(cx, |this, cx| {
                    let wide = |w: Pixels| w >= px(1100.);
                    if wide(this.line_width) != wide(bounds.size.width) {
                        cx.notify();
                    }
                    this.line_width = bounds.size.width;
                });
            })
            .child(self.identity(s, applied, t))
            .child(
                div()
                    .id("inspector-url-line")
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .when(s.state == FlowState::Failed, |this| this.text_color(t.err))
                    .tooltip(tooltip(title))
                    .child(
                        SelectableText::new("inspector-url-line-text", s.url.clone())
                            .selection_color(t.wire_bg),
                    ),
            )
            // `hidden @min-[1100px]:block`
            .when(self.line_width >= px(1100.), |this| {
                this.child(
                    div()
                        .flex_none()
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                        .text_color(t.faint)
                        .child(self.meta(s, cx)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(6.))
                    .children(self.actions(flow, applied, t)),
            )
            .child(self.close_inspector().mr(px(-6.)))
            .into_any_element()
    }
}

/// In two panes, everything but the answer is on the left.
const LEFT_TABS: [TopTab; 4] = [
    TopTab::Summary,
    TopTab::Request,
    TopTab::Cookies,
    TopTab::Auth,
];
const ALL_TABS: [TopTab; 5] = [
    TopTab::Summary,
    TopTab::Request,
    TopTab::Response,
    TopTab::Cookies,
    TopTab::Auth,
];

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        if std::mem::take(&mut self.follow_pending) {
            self.follow_search(window, cx);
        }
        self.tree_shown = false;
        let Some(flow) = self.detail.clone() else {
            self.tree.update(cx, |tree, cx| tree.unmount(cx));
            return div()
                .size_full()
                .bg(t.panel)
                .child(empty_state(&t, "Select a flow to inspect it"))
                .into_any_element();
        };
        let applied = applied(&flow.summary, self.app.read(cx).rules.as_ref());
        let head = if self.stacked {
            self.header(&flow, &applied, &t, cx)
        } else {
            self.header_line(&flow, &applied, &t, cx)
        };
        let banners = self.banners(&flow, &applied, &t);
        let actions = self.stacked.then(|| self.actions(&flow, &applied, &t));
        let body = if self.stacked {
            let tab = self.tab;
            let pane = self.pane_of(tab);
            self.pane(pane, &ALL_TABS, tab, &flow, &applied, &t, window, cx)
        } else {
            let left_tab = self.left_tab;
            let left = self.pane(
                Pane::Request,
                &LEFT_TABS,
                left_tab,
                &flow,
                &applied,
                &t,
                window,
                cx,
            );
            let right = self.pane(
                Pane::Response,
                &[TopTab::Response],
                TopTab::Response,
                &flow,
                &applied,
                &t,
                window,
                cx,
            );
            splitter(&self.panes)
                .first(Some(left))
                .second(Some(right))
                .into_any_element()
        };
        if !self.tree_shown {
            self.tree.update(cx, |tree, cx| tree.unmount(cx));
        }
        div()
            .debug_selector(|| "inspector".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(t.panel)
            .child(head)
            .children(banners)
            .children(actions.map(|actions| {
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(t.line)
                    .px(px(16.))
                    .py(px(10.))
                    .children(actions)
            }))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

/// Where tests that show a whole window read flows from, in place of the host.
#[cfg(test)]
pub struct TestDetails(pub std::sync::Arc<proxyboy_logic::mock_traffic::Mock>);

#[cfg(test)]
impl gpui::Global for TestDetails {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atob_is_forgiving_as_the_web_view_is() {
        assert_eq!(atob("dXNlcjpwYXNz").as_deref(), Some("user:pass"));
        assert_eq!(atob("dXNlcjpwYXM").as_deref(), Some("user:pas"));
        assert_eq!(atob("dXNl cjpw\nYXNz").as_deref(), Some("user:pass"));
        assert_eq!(atob("YQ==").as_deref(), Some("a"));
        assert_eq!(atob("Y"), None);
        assert_eq!(atob("a-b_"), None);
    }

    #[test]
    fn basic_credentials_are_decoded() {
        let rows = auth_rows(&[header("Authorization", "Basic dXNlcjpwYTpzcw==")]);
        let shown: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.name.as_str(), r.value.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Scheme", "Basic"),
                ("Credentials", "dXNlcjpwYTpzcw=="),
                ("Username", "user"),
                ("Password", "pa:ss"),
            ]
        );
    }

    #[test]
    fn a_jwt_shows_its_claims() {
        // {"sub":"1","n":2}
        let token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIiwibiI6Mn0.sig";
        let rows = auth_rows(&[header("authorization", format!("Bearer {token}"))]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].name, "JWT payload");
        assert_eq!(rows[2].value, "{\n  \"sub\": \"1\",\n  \"n\": 2\n}");
        // Not decodable: only the raw rows.
        assert_eq!(
            auth_rows(&[header("authorization", "Bearer a.%.c")]).len(),
            2
        );
        assert!(auth_rows(&[]).is_empty());
    }

    #[test]
    fn labels_of_bodies() {
        let body = |text: Option<&str>, size: u64| BodyData {
            text: text.map(String::from),
            base64: None,
            size,
            truncated: false,
        };
        assert_eq!(body_label(None, None), "body");
        assert_eq!(body_label(Some(&body(Some(""), 0)), None), "body");
        assert_eq!(body_label(Some(&body(None, 3)), None), "body · binary");
        assert_eq!(
            body_label(Some(&body(Some("{}"), 2)), Some("text/plain")),
            "body · json"
        );
        assert_eq!(media_type(Some("Image/PNG; q=1")), "image/png");
    }

    // ------------------------------------------------------------ the keyboard

    use gpui::{TestAppContext, VisualTestContext};
    use proxyboy_logic::mock_traffic::{Mock, MockOptions};

    /// The frame's part: the `Window` context, where Esc is `Back`, and a control before
    /// the inspector to start tabbing from.
    struct Harness {
        frame: FocusHandle,
        before: FocusHandle,
        inspector: Entity<Inspector>,
        backs: usize,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.frame)
                .on_action(cx.listener(|this, _: &Back, _, _| this.backs += 1))
                .size_full()
                .flex()
                .flex_col()
                .child(div().id("before").track_focus(&self.before).h(px(20.)))
                .child(div().flex_1().min_h_0().child(self.inspector.clone()))
        }
    }

    /// A flow of the mock whose answer is a JSON body.
    fn json_flow() -> FlowDetail {
        let mock = Mock::new(
            MockOptions {
                seed: 60,
                quiet: true,
                ..MockOptions::default()
            },
            1_700_000_000_000,
        );
        (1..200)
            .filter_map(|id| mock.get_flow(id))
            .find(|flow| {
                header_value(&flow.response_headers, "content-type")
                    .is_some_and(|kind| kind.contains("json"))
                    && flow
                        .response_body
                        .as_ref()
                        .is_some_and(|body| body.text.as_deref().is_some_and(|t| t.len() > 20))
            })
            .expect("the mock answers some flows with JSON")
    }

    fn setup(cx: &mut TestAppContext) -> (Entity<Harness>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let app = cx.new(|_| AppModel::default());
        let flows = cx.new(|_| Flows::default());
        let ui = cx.new(Ui::new);
        let devices = cx.new(|_| Devices::default());
        let detail = json_flow();
        // Under gpui-component's Root, as main.rs opens the window: Tab is bound there.
        let mut made = None;
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let frame = cx.focus_handle();
            let inspector = cx.new(|cx| {
                let mut inspector = Inspector::new(
                    app,
                    flows,
                    ui,
                    devices,
                    frame.clone(),
                    DetailLayout::Right,
                    window,
                    cx,
                );
                inspector.set_detail(Some(detail), cx);
                inspector
            });
            let harness = cx.new(|cx| Harness {
                frame,
                before: cx.focus_handle().tab_stop(true),
                inspector,
                backs: 0,
            });
            made = Some(harness.clone());
            gpui_component::Root::new(harness, window, cx)
        });
        let harness = made.expect("made with the window");
        // Focus and blur are only heard in an active window.
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (harness, cx)
    }

    fn inspector(harness: &Entity<Harness>, cx: &mut VisualTestContext) -> Entity<Inspector> {
        harness.read_with(cx, |harness, _| harness.inspector.clone())
    }

    /// The Response body's editor has the keyboard.
    fn in_body(harness: &Entity<Harness>, cx: &mut VisualTestContext) -> bool {
        let inspector = inspector(harness, cx);
        inspector.update_in(cx, |inspector, window, cx| {
            let code = inspector.codes[Pane::Response.at()].read(cx);
            code.editor().focus_handle(cx).is_focused(window)
        })
    }

    #[gpui::test]
    fn tab_reaches_the_body_and_leaves_it_and_command_f_finds_in_it(cx: &mut TestAppContext) {
        let (harness, cx) = setup(cx);
        harness.update_in(cx, |harness, window, cx| window.focus(&harness.before, cx));
        cx.run_until_parked();

        // Tab after Tab, in the order of the page, onto the body.
        let mut presses = 0;
        while !in_body(&harness, cx) {
            presses += 1;
            assert!(presses < 40, "Tab never reached the Response body");
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
        }

        // ⌘F there is the pane's own find box, with its count.
        cx.simulate_keystrokes("cmd-f");
        cx.run_until_parked();
        let inspector = inspector(&harness, cx);
        let input_focused = inspector.update_in(cx, |inspector, window, cx| {
            inspector.finds[Pane::Response.at()]
                .input
                .focus_handle(cx)
                .is_focused(window)
        });
        assert!(input_focused);
        cx.simulate_input(":");
        cx.run_until_parked();
        let count =
            inspector.read_with(cx, |inspector, cx| inspector.code_count(Pane::Response, cx));
        assert!(count > 0);

        // Escape on the box's buttons is the window's (FindBox handles it in the input).
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let open = |cx: &mut VisualTestContext| {
            inspector.read_with(cx, |inspector, _| inspector.finds[Pane::Response.at()].open)
        };
        assert!(open(cx));
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 1);
        // In the field it closes the box, and goes no further.
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!open(cx));
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 1);

        // Back into the body (Shift-Tab from the find box goes the other way, so focus
        // it as a click would), and Tab leaves it again.
        inspector.update_in(cx, |inspector, window, cx| {
            let handle = inspector.codes[Pane::Response.at()]
                .read(cx)
                .editor()
                .focus_handle(cx);
            window.focus(&handle, cx);
        });
        cx.run_until_parked();
        // App.tsx: "A code editor uses Escape itself".
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(in_body(&harness, cx));
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 1);

        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        assert!(!in_body(&harness, cx));
        let still_inside = inspector.update_in(cx, |inspector, window, cx| {
            inspector.codes[Pane::Response.at()]
                .read(cx)
                .editor()
                .focus_handle(cx)
                .contains_focused(window, cx)
        });
        assert!(!still_inside, "Tab stopped on something inside the editor");

        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        assert!(in_body(&harness, cx));
    }
}
