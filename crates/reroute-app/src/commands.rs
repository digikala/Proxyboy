//! Runs a command of the command bar against the app: the stores, the host, the views.
//! Ported from `src/features/commands.ts` (`runCommand`), `src/features/flowActions.ts`
//! (what can be done with a captured flow: the inspector's buttons, the row menu, the
//! command bar's "ON #id" rows and the ⌥ keys) and `src/features/openTool.ts`.
//!
//! The Diff parts of flowActions (`diffSide`, `diffFlows`, `diffWith`) live with the
//! compare store in `screens::diff::model` and are re-exported here. The menu runs its
//! items through `run_command` as well.
//!
//! As in commands.ts, a failure is reported in a toast, never thrown: each async step
//! turns its error into the toast text the React store shows.

use gpui::{App, AsyncApp, Entity};
use reroute_core::flow::FlowState;
use reroute_core::rules::matcher::{MatchMode, Matcher};
use reroute_core::rules::{ExposedPort, MockRule, MockTarget, RedirectRule, ScriptRule};
use reroute_core::{FlowSummary, Rules};
use reroute_host::mcp::McpPrefs;

use crate::bridge;
use crate::model::app::AppModel;
use crate::model::flows::Flows;
use crate::model::ui::{
    self, ConnectPart, DetailLayout, PairRequest, RuleToolView, ToolDraft, ToolTarget, Ui, View,
};
use reroute_logic::command::{stored_pattern, CaptureAction, Card, Command, LayoutChoice};
use reroute_logic::drafts::{
    extension_for, new_exposed_port, new_mock_rule, new_redirect_rule, new_script_rule,
    split_host_url,
};
use reroute_logic::filters::{matches_url, TextField, TextOp};
use reroute_logic::format::{new_id, to_http_message};
use reroute_logic::platform::{ends_like_folder, expand_home_path, IS_WINDOWS};
use reroute_logic::store_parts::key_count;
use reroute_logic::tools::RuleTool;

pub use crate::screens::diff::model::{diff_flows, diff_with};

impl Stores {
    pub fn new(ui: &Entity<Ui>, app: &Entity<AppModel>, flows: &Entity<Flows>) -> Self {
        Self {
            ui: ui.clone(),
            app: app.clone(),
            flows: flows.clone(),
        }
    }
}

/// mcp.ts: the endpoint's port when none was saved.
const MCP_DEFAULT_PORT: u16 = 9191;

/// The stores a command acts on (`useUi`, `useApp`, `useFlows`).
#[derive(Clone)]
pub struct Stores {
    pub ui: Entity<Ui>,
    pub app: Entity<AppModel>,
    pub flows: Entity<Flows>,
}

fn toast(ui: &Entity<Ui>, message: impl Into<String>, cx: &mut App) {
    let message = message.into();
    ui.update(cx, |ui, cx| ui.show_toast(message, cx));
}

fn toast_async(ui: &Entity<Ui>, message: impl Into<String>, cx: &mut AsyncApp) {
    let message = message.into();
    ui.update(cx, |ui, cx| ui.show_toast(message, cx));
}

/// `install cli`: the Connect screen's "Install the reroute command" as a line of the
/// command bar. It is the app's own line, as in the terminal UI, not a verb of the shared
/// grammar: it takes no slots and acts on no flow.
pub const INSTALL_CLI_WORD: &str = "install cli";

/// What Enter does on `install cli`, as the bar's row and the Connect button say it.
pub const INSTALL_CLI_LABEL: &str = "Install the reroute command";

/// Whether the line is `install cli`. Case and the spaces between words do not matter.
pub fn is_install_cli(line: &str) -> bool {
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    words.eq_ignore_ascii_case(INSTALL_CLI_WORD)
}

/// The toast for what `install cli` answered.
pub fn cli_installed_message(installed: &Result<String, String>) -> String {
    match installed {
        Ok(path) => format!("Installed {path}"),
        Err(error) => format!("Could not install: {error}"),
    }
}

/// `install cli` from the command bar: links the command and says how it went in a
/// toast. The Connect screen's button does the same and keeps a failure on its card.
pub fn install_cli(ui: &Entity<Ui>, cx: &mut App) {
    let installed = bridge::host(cx).install_cli();
    let ui = ui.clone();
    cx.spawn(async move |cx| {
        let message = cli_installed_message(&installed.await);
        toast_async(&ui, message, cx);
    })
    .detach();
}

/// Does what the command says. `method` is the HTTP method the rule should match, when the
/// URL was picked from the suggestions (a suggestion stands for one method). Without it
/// the rule matches any method.
pub fn run_command(command: Command, method: Option<String>, stores: &Stores, cx: &mut App) {
    let ui = &stores.ui;
    match command {
        Command::Capture { action } => capture(action, stores, cx),
        Command::Find { text } => ui.update(cx, |ui, cx| {
            ui.set_view(View::Capture, cx);
            if !text.is_empty() {
                ui.set_text_filter(
                    |filter| {
                        filter.enabled = true;
                        filter.field = TextField::Any;
                        filter.op = TextOp::Contains;
                        filter.text = text;
                    },
                    cx,
                );
            }
            ui.set_find_open(true, cx);
            // The row's field takes the focus once the row is on screen.
            ui.focus_filter_text(cx);
        }),
        Command::Jump { id } => {
            if stores.flows.read(cx).by_id.contains_key(&id) {
                ui.update(cx, |ui, cx| ui.open_flow(id, cx));
            } else {
                toast(ui, format!("No flow #{id}"), cx);
            }
        }
        Command::Mock { url, path } => match (url, path) {
            (None, _) => open_tool(RuleTool::Mock, None, ui, cx),
            (Some(url), None) => mock_from_capture(url, method, stores, cx),
            (Some(url), Some(path)) => mock_from_path(url, path, method, stores, cx),
        },
        Command::Redirect { url, to } => match (url, to) {
            (Some(url), Some(to)) => redirect(url, to, method, stores, cx),
            _ => open_tool(RuleTool::Redirect, None, ui, cx),
        },
        Command::Script { url } => match url {
            Some(url) => script(url, method, stores, cx),
            None => open_tool(RuleTool::Script, None, ui, cx),
        },
        Command::Store { key } => open_store(key, ui, cx),
        Command::ClearStore => {
            clear_store(ui, cx);
            ui.update(cx, |ui, cx| ui.open_store(None, cx));
        }
        Command::Expose {
            port,
            host,
            host_port,
        } => match port {
            Some(port) => expose(port, host, host_port, stores, cx),
            None => open_tool(RuleTool::Expose, None, ui, cx),
        },
        // The pair panel picks a paired-only port, and offers to make one when there is
        // none.
        Command::Pair { port } => ui.update(cx, |ui, cx| {
            ui.open_tool_view(
                RuleToolView::Expose,
                ToolTarget {
                    pair: Some(PairRequest { port }),
                    ..ToolTarget::default()
                },
                cx,
            )
        }),
        Command::Diff { a, b } => {
            crate::screens::diff::model::diff_command(a, b, &stores.flows, ui, cx)
        }
        Command::Trace { text } => ui.update(cx, |ui, cx| {
            ui.set_trace_filter(|filter| filter.text = text, cx);
            ui.set_view(View::Trace, cx);
        }),
        Command::Connect { card } => {
            ui.update(cx, |ui, cx| ui.open_connect(card.map(connect_part), cx))
        }
        Command::Skip { host } => match host {
            Some(host) => skip(host, stores, cx),
            None => ui.update(cx, |ui, cx| ui.open_connect(Some(ConnectPart::Skip), cx)),
        },
        Command::Delegate { on } => delegate(on, stores, cx),
        Command::Settings => ui.update(cx, |ui, cx| {
            ui.open_connect(Some(ConnectPart::Settings), cx)
        }),
        Command::Theme { theme } => ui::set_theme(theme, cx),
        Command::Layout { layout } => {
            ui.update(cx, |ui, cx| ui.set_detail_layout(detail_layout(layout), cx))
        }
        Command::Sources => ui.update(cx, |ui, cx| ui.toggle_sources(cx)),
        Command::Follow { on } => ui.update(cx, |ui, cx| ui.set_follow(on, cx)),
        Command::Update => crate::model::update::check_for_update(ui.clone(), cx),
    }
}

fn capture(action: CaptureAction, stores: &Stores, cx: &mut App) {
    stores
        .ui
        .update(cx, |ui, cx| ui.set_view(View::Capture, cx));
    match action {
        CaptureAction::Pause | CaptureAction::Resume => stores.app.update(cx, |app, cx| {
            app.set_capturing(action == CaptureAction::Resume, cx)
        }),
        // Clears the trace lines too: the engine keeps them with the flows.
        CaptureAction::Clear => bridge::host(cx).clear_flows(None),
        CaptureAction::Show => {}
    }
}

/// `store <key>`: the Store panel at that key. A key the store does not hold opens the
/// panel as it is and says so.
fn open_store(key: Option<String>, ui: &Entity<Ui>, cx: &mut App) {
    let key = match key {
        Some(key) if !bridge::host(cx).kv_has(&key) => {
            toast(ui, format!("Nothing stored under “{key}”"), cx);
            None
        }
        key => key,
    };
    ui.update(cx, |ui, cx| ui.open_store(key, cx));
}

/// Empties the script store at once, as `capture clear` empties the capture, and says
/// how much went.
pub fn clear_store(ui: &Entity<Ui>, cx: &mut App) {
    let host = bridge::host(cx);
    let count = host.kv_len();
    host.kv_clear();
    let message = if count == 0 {
        "The store is already empty".to_string()
    } else {
        format!("Cleared {} from the store", key_count(count))
    };
    toast(ui, message, cx);
}

pub fn connect_part(card: Card) -> ConnectPart {
    match card {
        Card::Mac => ConnectPart::Mac,
        Card::Android => ConnectPart::Android,
        Card::Ios => ConnectPart::Ios,
        Card::Agents => ConnectPart::Agents,
    }
}

pub fn detail_layout(layout: LayoutChoice) -> DetailLayout {
    match layout {
        LayoutChoice::Right => DetailLayout::Right,
        LayoutChoice::Bottom => DetailLayout::Bottom,
        LayoutChoice::Hidden => DetailLayout::Hidden,
    }
}

pub fn tool_view(tool: RuleTool) -> RuleToolView {
    match tool {
        RuleTool::Mock => RuleToolView::Mock,
        RuleTool::Redirect => RuleToolView::Redirect,
        RuleTool::Script => RuleToolView::Script,
        RuleTool::Expose => RuleToolView::Expose,
    }
}

/// `openTool`: a tool's screen, at one of its rules when given.
pub fn open_tool(tool: RuleTool, rule_id: Option<String>, ui: &Entity<Ui>, cx: &mut App) {
    ui.update(cx, |ui, cx| {
        ui.open_tool_view(
            tool_view(tool),
            ToolTarget {
                rule_id,
                ..ToolTarget::default()
            },
            cx,
        )
    });
}

// ---------------------------------------------------------------- rules

fn matcher(url: &str, method: Option<String>) -> Matcher {
    Matcher {
        url: stored_pattern(url),
        method: method.unwrap_or_else(|| "ANY".to_string()),
        mode: MatchMode::Wildcard,
        include_subpaths: false,
    }
}

/// How a rule's match reads in a toast: `GET *://api.shop.test/v1/home`.
fn described(matcher: &Matcher) -> String {
    format!("{} {}", matcher.method, matcher.url)
}

/// A rule made by a command, for the tool it belongs to (tools.ts `AnyRule`).
enum NewRule {
    Mock(MockRule),
    Redirect(RedirectRule),
    Script(ScriptRule),
    Expose(ExposedPort),
}

impl NewRule {
    fn id(&self) -> &str {
        match self {
            NewRule::Mock(rule) => &rule.id,
            NewRule::Redirect(rule) => &rule.id,
            NewRule::Script(rule) => &rule.id,
            NewRule::Expose(rule) => &rule.id,
        }
    }

    fn tool(&self) -> RuleTool {
        match self {
            NewRule::Mock(_) => RuleTool::Mock,
            NewRule::Redirect(_) => RuleTool::Redirect,
            NewRule::Script(_) => RuleTool::Script,
            NewRule::Expose(_) => RuleTool::Expose,
        }
    }
}

fn has_rule(rules: &Rules, id: &str) -> bool {
    rules.mocks.iter().any(|rule| rule.id == id)
        || rules.redirects.iter().any(|rule| rule.id == id)
        || rules.scripts.iter().any(|rule| rule.id == id)
        || rules.exposed_ports.iter().any(|rule| rule.id == id)
}

/// Saves a new rule first in its tool's list, switched on, with the tool's own switch on
/// too: a typed command is meant to apply. First, because the first enabled rule that
/// matches wins, so the rule just made takes over from older ones for the same URL.
/// Resolves to false when the save failed; the store has said why.
async fn add_rule(found: &NewRule, stores: &Stores, cx: &mut AsyncApp) -> bool {
    let Some(mut next) = stores.app.read_with(cx, |app, _| app.rules.clone()) else {
        toast_async(&stores.ui, "The rules are not loaded yet", cx);
        return false;
    };
    match found {
        NewRule::Mock(rule) => {
            next.mocks_enabled = true;
            next.mocks.insert(0, rule.clone());
        }
        NewRule::Redirect(rule) => {
            next.redirects_enabled = true;
            next.redirects.insert(0, rule.clone());
        }
        NewRule::Script(rule) => {
            next.scripts_enabled = true;
            next.scripts.insert(0, rule.clone());
        }
        NewRule::Expose(rule) => {
            next.exposed_ports_enabled = true;
            next.exposed_ports.insert(0, rule.clone());
        }
    }
    let saved = stores.app.update(cx, |app, cx| app.save_rules(next, cx));
    // The rules could not be read back either: runCommand's catch says why, and nothing
    // opens.
    if let Err(error) = saved.await {
        toast_async(&stores.ui, error, cx);
        return false;
    }
    // A failed save puts the rules back as the engine has them.
    let id = found.id().to_string();
    stores.app.read_with(cx, |app, _| {
        app.rules.as_ref().is_some_and(|rules| has_rule(rules, &id))
    })
}

/// Saves the rule, opens its tool at it and says what now happens.
async fn add_and_open(found: NewRule, message: String, stores: &Stores, cx: &mut AsyncApp) {
    if !add_rule(&found, stores, cx).await {
        return;
    }
    let (tool, id) = (found.tool(), found.id().to_string());
    let ui = stores.ui.clone();
    cx.update(|cx| {
        open_tool(tool, Some(id), &ui, cx);
        toast(&ui, message, cx);
    });
}

/// The newest completed flow the matcher takes, or None.
fn newest_matching(matcher: &Matcher, flows: &Flows) -> Option<u64> {
    flows.order.iter().rev().copied().find(|id| {
        let Some(flow) = flows.by_id.get(id) else {
            return false;
        };
        if flow.state != FlowState::Completed || flow.status.is_none() {
            return false;
        }
        if matcher.method != "ANY" && flow.method.to_uppercase() != matcher.method.to_uppercase() {
            return false;
        }
        matches_url(
            &matcher.url,
            matcher.mode,
            matcher.include_subpaths,
            &flow.url,
        )
    })
}

fn mock_from_capture(url: String, method: Option<String>, stores: &Stores, cx: &mut App) {
    let mut rule = new_mock_rule(new_id());
    rule.matcher = matcher(&url, method);
    let host = bridge::host(cx);
    let detail =
        newest_matching(&rule.matcher, stores.flows.read(cx)).and_then(|id| host.get_flow(id));
    let answered = detail.filter(|detail| detail.summary.status.is_some());
    // Nothing captured for it yet: the file starts empty, to be written in the editor.
    let content = answered.as_ref().map(to_http_message).unwrap_or_default();
    let from = match &answered {
        Some(detail) => format!("the answer of #{}", detail.summary.id),
        None => "an empty file, for now".to_string(),
    };
    let written = host.write_mock_file(
        rule.id.clone(),
        content.clone(),
        extension_for(&content).to_string(),
    );
    let stores = stores.clone();
    cx.spawn(async move |cx| {
        let path = match written.await {
            Ok(path) => path,
            Err(error) => {
                return toast_async(
                    &stores.ui,
                    format!("Could not save the mock's file: {error}"),
                    cx,
                );
            }
        };
        rule.target = MockTarget::File {
            path,
            managed: true,
        };
        let message = format!("Mock on: {} answers with {from}", described(&rule.matcher));
        add_and_open(NewRule::Mock(rule), message, &stores, cx).await;
    })
    .detach();
}

/// The engine reads a mock's path as it is: it does not expand `~`. So a leading `~` is
/// replaced with the home folder here, where it is known.
fn expand_home(path: &str) -> String {
    if expand_home_path(path, "", IS_WINDOWS) == path {
        return path.to_string();
    }
    match dirs::home_dir() {
        Some(home) => expand_home_path(path, &home.to_string_lossy(), IS_WINDOWS),
        None => path.to_string(),
    }
}

/// File or folder. The engine serves a folder by looking the rest of the request's path up
/// inside it, and a file as the whole answer. A path ending in `/` is a folder; otherwise
/// the file is read: one that reads is a file, one the system says is a directory is a
/// folder. A path that does not exist yet is a file when its last part has an extension.
fn folder_as_written(path: &str) -> Option<MockTarget> {
    if !ends_like_folder(path, IS_WINDOWS) {
        return None;
    }
    let path = if path.chars().count() > 1 {
        if IS_WINDOWS {
            path.trim_end_matches(['\\', '/'])
        } else {
            path.trim_end_matches('/')
        }
    } else {
        path
    };
    Some(MockTarget::Directory {
        path: path.to_string(),
    })
}

/// What reading the path said about it (`mockTarget` after the read).
fn target_by_reading(path: String, read: Result<String, String>) -> MockTarget {
    let Err(error) = read else {
        return MockTarget::File {
            path,
            managed: false,
        };
    };
    let error = error.to_lowercase();
    if error.contains("is a directory") || error.contains("os error 21") {
        return MockTarget::Directory { path };
    }
    let name = &path[path.rfind('/').map_or(0, |at| at + 1)..];
    if name.contains('.') {
        MockTarget::File {
            path,
            managed: false,
        }
    } else {
        MockTarget::Directory { path }
    }
}

fn mock_from_path(
    url: String,
    typed: String,
    method: Option<String>,
    stores: &Stores,
    cx: &mut App,
) {
    let path = expand_home(typed.trim());
    let mut rule = new_mock_rule(new_id());
    rule.matcher = matcher(&url, method);
    let probe = match folder_as_written(&path) {
        Some(folder) => Err(folder),
        None => Ok(bridge::host(cx).read_text_file(path.clone())),
    };
    let stores = stores.clone();
    cx.spawn(async move |cx| {
        let target = match probe {
            Err(folder) => folder,
            Ok(read) => target_by_reading(path, read.await),
        };
        let from = match &target {
            MockTarget::Directory { path } => format!("files in {path}"),
            MockTarget::File { path, .. } => path.clone(),
        };
        rule.target = target;
        let message = format!("Mock on: {} answers from {from}", described(&rule.matcher));
        add_and_open(NewRule::Mock(rule), message, &stores, cx).await;
    })
    .detach();
}

fn redirect(url: String, to: String, method: Option<String>, stores: &Stores, cx: &mut App) {
    let text = to.trim().to_string();
    let mut base = new_redirect_rule(new_id());
    base.matcher = matcher(&url, method);
    base.to_host = text.clone();
    // `localhost:3000` is split like a URL: host localhost, port 3000.
    let mut rule = split_host_url(&base);
    rule.to_host = rule.to_host.trim().to_string();
    rule.to_path = rule.to_path.trim().to_string();
    let query = rule.to_query.trim();
    rule.to_query = query.strip_prefix('?').unwrap_or(query).to_string();
    if rule.to_host.is_empty() {
        return toast(
            &stores.ui,
            "Say where to send the requests: a host, host:port or a URL",
            cx,
        );
    }
    let message = format!("Redirect on: {} → {text}", described(&rule.matcher));
    spawn_add_and_open(NewRule::Redirect(rule), message, stores, cx);
}

fn script(url: String, method: Option<String>, stores: &Stores, cx: &mut App) {
    let mut rule = new_script_rule(new_id());
    rule.matcher = matcher(&url, method);
    let message = format!(
        "Script on: {} runs the starter script",
        described(&rule.matcher)
    );
    spawn_add_and_open(NewRule::Script(rule), message, stores, cx);
}

fn expose(port: u16, host: Option<String>, host_port: Option<u16>, stores: &Stores, cx: &mut App) {
    let app = stores.app.read(cx);
    if app
        .status
        .as_ref()
        .is_some_and(|status| status.engine.port == port)
    {
        return toast(
            &stores.ui,
            format!("Port {port} is used by the proxy itself"),
            cx,
        );
    }
    let taken = app.rules.as_ref().and_then(|rules| {
        rules
            .exposed_ports
            .iter()
            .find(|rule| rule.local_port == port)
            .map(|rule| rule.enabled)
    });
    if let Some(enabled) = taken {
        let off = if enabled { "" } else { " (switched off)" };
        return toast(
            &stores.ui,
            format!("Port {port} is already exposed{off}"),
            cx,
        );
    }
    let mut rule = new_exposed_port(new_id());
    rule.local_port = port;
    // Any host: each request names its server, and only paired devices may use the port.
    let message = match host {
        None => {
            rule.any_domain = true;
            rule.paired_only = true;
            format!("Exposed port :{port} → any host, paired devices only")
        }
        Some(host) => {
            rule.remote_host = host.trim().to_string();
            rule.remote_port = host_port.unwrap_or(443);
            format!(
                "Exposed port :{port} → {}:{}",
                rule.remote_host, rule.remote_port
            )
        }
    };
    spawn_add_and_open(NewRule::Expose(rule), message, stores, cx);
}

fn spawn_add_and_open(found: NewRule, message: String, stores: &Stores, cx: &mut App) {
    let stores = stores.clone();
    cx.spawn(async move |cx| add_and_open(found, message, &stores, cx).await)
        .detach();
}

// ---------------------------------------------------------------- the rest

/// The host as `skip` saves it: without a port.
fn skipped_name(typed: &str) -> String {
    let name = typed.trim();
    match name.rfind(':') {
        Some(at) if at + 1 < name.len() && name[at + 1..].bytes().all(|b| b.is_ascii_digit()) => {
            name[..at].to_string()
        }
        _ => name.to_string(),
    }
}

fn skip(typed: String, stores: &Stores, cx: &mut App) {
    let name = skipped_name(&typed);
    let Some(settings) = stores.app.read(cx).settings.clone() else {
        return toast(&stores.ui, "The settings are not loaded yet", cx);
    };
    if settings.ssl_exclude.contains(&name) {
        return toast(&stores.ui, format!("{name} is already skipped"), cx);
    }
    let mut next = settings;
    next.ssl_exclude.push(name.clone());
    let saved = stores.app.update(cx, |app, cx| app.save_settings(next, cx));
    let stores = stores.clone();
    cx.spawn(async move |cx| {
        saved.await;
        // save_settings reports its own failure and then leaves the settings as they were.
        let skipped = stores.app.read_with(cx, |app, _| {
            app.settings
                .as_ref()
                .is_some_and(|settings| settings.ssl_exclude.contains(&name))
        });
        if skipped {
            toast_async(
                &stores.ui,
                format!("{name} is skipped: left encrypted from now on"),
                cx,
            );
        }
    })
    .detach();
}

/// commands.ts `delegate`: switches the endpoint and says where agents connect.
fn delegate(on: bool, stores: &Stores, cx: &mut App) {
    let (ui, app) = (stores.ui.clone(), stores.app.clone());
    cx.spawn(async move |cx| {
        if app.read_with(cx, |app, _| app.mcp.is_none()) {
            let loaded = app.update(cx, |app, cx| app.load_mcp(cx));
            if let Err(error) = loaded.await {
                return toast_async(&ui, error, cx);
            }
        }
        let port = app.read_with(cx, |app, _| {
            app.mcp.as_ref().map_or(MCP_DEFAULT_PORT, |mcp| mcp.port)
        });
        let saved = app.update(cx, |app, cx| {
            app.save_mcp_prefs(McpPrefs { enabled: on, port }, cx)
        });
        let message = match saved.await {
            Err(error) => error,
            Ok(_) if !on => "AI agents: off".to_string(),
            Ok(status) => match status.error {
                Some(error) => format!("AI agents could not start: {error}"),
                None if status.running => format!("AI agents connect at {}", status.url),
                None => "AI agents: not running".to_string(),
            },
        };
        toast_async(&ui, message, cx);
    })
    .detach();
}

// ---------------------------------------------------------------- flow actions

/// What can be done with one flow from the ⌥ keys and the command bar's "ON #id" rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowVerb {
    Mock,
    Redirect,
    Script,
    Diff,
}

/// Runs a flow verb on a flow (App.tsx `FLOW_KEYS`).
pub fn run_flow_verb(verb: FlowVerb, flow: &FlowSummary, ui: &Entity<Ui>, cx: &mut App) {
    match verb {
        FlowVerb::Mock => mock_from_flow(flow, ui, cx),
        FlowVerb::Redirect => redirect_from_flow(flow, ui, cx),
        FlowVerb::Script => script_from_flow(flow, ui, cx),
        FlowVerb::Diff => diff_with(flow.id, ui, cx),
    }
}

/// Matches the flow's own URL: its scheme, host and path, for its method.
pub fn matcher_for(flow: &FlowSummary) -> Matcher {
    let pathname = flow.path.split('?').next().unwrap_or("");
    Matcher {
        // Trailing * so the rule keeps matching when query parameters change.
        url: format!("{}://{}{}*", flow.scheme, flow.host, pathname),
        method: flow.method.clone(),
        mode: MatchMode::Wildcard,
        include_subpaths: false,
    }
}

/// Opens a new mock filled with the flow's captured answer, not saved yet.
pub fn mock_from_flow(flow: &FlowSummary, ui: &Entity<Ui>, cx: &mut App) {
    let detail = bridge::host(cx).get_flow(flow.id);
    // No name: the screen then titles the rule by what it matches.
    let mut rule = new_mock_rule(new_id());
    rule.matcher = matcher_for(flow);
    let content = match detail {
        Some(detail) if detail.summary.status.is_some() => to_http_message(&detail),
        _ => "HTTP/1.1 200 OK\ncontent-type: application/json\n\n{}\n".to_string(),
    };
    open_draft(
        RuleToolView::Mock,
        ToolDraft::Mock { rule, content },
        ui,
        cx,
    );
}

/// Opens a new redirect for the flow's host, not saved yet.
pub fn redirect_from_flow(flow: &FlowSummary, ui: &Entity<Ui>, cx: &mut App) {
    let mut rule = new_redirect_rule(new_id());
    rule.matcher = matcher_for(flow);
    rule.to_scheme = flow.scheme.clone();
    open_draft(RuleToolView::Redirect, ToolDraft::Redirect { rule }, ui, cx);
}

/// Opens a new script for the flow's URL with the starter script, not saved yet.
pub fn script_from_flow(flow: &FlowSummary, ui: &Entity<Ui>, cx: &mut App) {
    let mut rule = new_script_rule(new_id());
    rule.matcher = matcher_for(flow);
    open_draft(RuleToolView::Script, ToolDraft::Script { rule }, ui, cx);
}

fn open_draft(tool: RuleToolView, draft: ToolDraft, ui: &Entity<Ui>, cx: &mut App) {
    ui.update(cx, |ui, cx| {
        ui.open_tool_view(
            tool,
            ToolTarget {
                draft: Some(draft),
                ..ToolTarget::default()
            },
            cx,
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use reroute_core::flow::FlowSource;

    fn flow(
        id: u64,
        method: &str,
        url: &str,
        state: FlowState,
        status: Option<u16>,
    ) -> FlowSummary {
        let (scheme, rest) = url.split_once("://").unwrap();
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        FlowSummary {
            id,
            method: method.into(),
            url: url.into(),
            scheme: scheme.into(),
            host: host.into(),
            path: path.into(),
            client: String::new(),
            client_addr: String::new(),
            status,
            state,
            started_at: 0,
            duration_ms: None,
            request_size: 0,
            response_size: None,
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: Vec::new(),
            rule_ids: Vec::new(),
            is_websocket: false,
            error: None,
        }
    }

    #[test]
    fn a_flows_matcher_takes_its_url_without_the_query() {
        let flow = flow(
            1,
            "GET",
            "https://api.test/v1/cart?x=1",
            FlowState::Pending,
            None,
        );
        let matcher = matcher_for(&flow);
        assert_eq!(matcher.url, "https://api.test/v1/cart*");
        assert_eq!(matcher.method, "GET");
        assert!(!matcher.include_subpaths);
    }

    #[test]
    fn a_typed_url_matches_any_scheme_and_the_picked_method() {
        let m = matcher("api.test/v1/*", None);
        assert_eq!(m.url, "*://api.test/v1/*");
        assert_eq!(m.method, "ANY");
        assert_eq!(
            described(&matcher("api.test/a", Some("GET".into()))),
            "GET *://api.test/a"
        );
    }

    #[test]
    fn the_newest_answered_flow_is_the_one_mocked() {
        let mut flows = Flows::default();
        for f in [
            flow(
                1,
                "GET",
                "https://api.test/a",
                FlowState::Completed,
                Some(200),
            ),
            flow(
                2,
                "POST",
                "https://api.test/a",
                FlowState::Completed,
                Some(201),
            ),
            flow(3, "GET", "https://api.test/a", FlowState::Pending, None),
        ] {
            flows.order.push(f.id);
            flows.by_id.insert(f.id, f);
        }
        assert_eq!(
            newest_matching(&matcher("api.test/a", None), &flows),
            Some(2)
        );
        assert_eq!(
            newest_matching(&matcher("api.test/a", Some("get".into())), &flows),
            Some(1)
        );
        assert_eq!(
            newest_matching(&matcher("other.test/a", None), &flows),
            None
        );
    }

    #[gpui::test]
    fn a_flow_action_opens_its_tool_with_a_draft(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let ui = cx.new(Ui::new);
        let flow = flow(
            4,
            "GET",
            "https://api.test/v1/cart?x=1",
            FlowState::Completed,
            Some(200),
        );
        cx.update(|cx| run_flow_verb(FlowVerb::Redirect, &flow, &ui, cx));
        ui.read_with(cx, |ui, _| {
            assert_eq!(ui.view, View::Rule(RuleToolView::Redirect));
            let request = ui.tool_request.as_ref().expect("a request for the screen");
            let Some(ToolDraft::Redirect { rule }) = &request.draft else {
                panic!("a redirect draft");
            };
            assert_eq!(rule.matcher.url, "https://api.test/v1/cart*");
            assert_eq!(rule.to_scheme, "https");
        });
    }

    #[test]
    fn skip_drops_the_port() {
        assert_eq!(skipped_name(" api.test:443 "), "api.test");
        assert_eq!(skipped_name("api.test"), "api.test");
        assert_eq!(skipped_name("api.test:"), "api.test:");
    }

    #[test]
    fn install_cli_is_the_line_whatever_the_case_and_spaces() {
        for line in ["install cli", "Install  CLI", "  install\tcli "] {
            assert!(is_install_cli(line), "{line:?}");
        }
        for line in ["install", "install cl", "install cli now", "cli install"] {
            assert!(!is_install_cli(line), "{line:?}");
        }
        // Not a verb of the shared grammar: the line alone would be a find.
        assert!(reroute_logic::command::parse_command("install cli")
            .verb
            .is_none());
    }

    #[test]
    fn install_cli_says_how_it_went_in_the_terminal_uis_words() {
        assert_eq!(
            cli_installed_message(&Ok("/usr/local/bin/reroute".into())),
            "Installed /usr/local/bin/reroute"
        );
        assert_eq!(
            cli_installed_message(&Err("/usr/local/bin is not writable.".into())),
            "Could not install: /usr/local/bin is not writable."
        );
    }
}
