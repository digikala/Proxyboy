//! Runs a command of the command bar against the model and the host. Ported from
//! `crates/reroute-app/src/commands.rs` (`runCommand` of commands.ts, the flow actions of
//! flowActions.ts and `openTool`).
//!
//! What the app awaited inside a `cx.spawn` is a `HostRequest` here, with what follows it
//! parked in `model.command.waiting` (`model/command.rs`); `answered` runs it when the
//! host's answer arrives. As in the app, a failure is reported in a toast, never thrown,
//! with the app's words.
//!
//! The flow verbs of the row menu (WP6) are `views::flow_table::run_flow_verb`; the ⌥
//! keys and the bar's "ON #id" rows come through `run_flow_verb` here, which adds Diff.

use reroute_core::flow::FlowState;
use reroute_core::rules::matcher::{MatchMode, Matcher};
use reroute_core::rules::MockTarget;
use reroute_core::Rules;
use reroute_host::mcp::McpPrefs;
use reroute_logic::command::{stored_pattern, CaptureAction, Card, Command, LayoutChoice};
use reroute_logic::diff_parts::{ComparePart, Side};
use reroute_logic::drafts::{
    extension_for, new_exposed_port, new_mock_rule, new_redirect_rule, new_script_rule,
    split_host_url,
};
use reroute_logic::filters::{matches_url, TextField, TextOp};
use reroute_logic::format::{new_id, to_http_message};
use reroute_logic::platform::{ends_like_folder, expand_home_path, IS_WINDOWS};
use reroute_logic::tools::RuleTool;

use crate::model::command::Waiting;
use crate::model::flows::Flows;
use crate::model::table::{FlowCommand, FlowVerb as RowVerb};
use crate::model::ui::{ConnectPart, DetailLayout, PairRequest, RuleToolView, ToolTarget, View};
use crate::model::Model;
use crate::msg::{HostRequest, HostResult};
use crate::views::flow_table;

/// The one line the terminal runs that the app has as a menu item instead (Reroute ▸
/// Quit Reroute, ⌘Q): there is no menu bar here (PLAN.md section 4, "Shutdown").
pub const QUIT_WORD: &str = "quit";
/// The menu item's label, shown as what Enter does.
pub const QUIT_LABEL: &str = "Quit Reroute";

/// Whether the line is `quit`.
pub fn is_quit(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case(QUIT_WORD)
}

/// `install cli` (PLAN.md decision 1): the Connect screen's "Install the reroute
/// command" as a line, through the same host call.
pub const INSTALL_CLI_WORD: &str = "install cli";

/// The terminal's own lines, which the command bar shows as one row saying what Enter
/// does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalLine {
    Quit,
    InstallCli,
}

impl TerminalLine {
    /// What Enter does, as the row says it.
    pub fn label(self) -> &'static str {
        match self {
            TerminalLine::Quit => QUIT_LABEL,
            TerminalLine::InstallCli => "Install the reroute command",
        }
    }
}

/// The terminal line `line` is, if it is one. Case and the spaces between words do not
/// matter.
pub fn terminal_line(line: &str) -> Option<TerminalLine> {
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if is_quit(&words) {
        Some(TerminalLine::Quit)
    } else if words.eq_ignore_ascii_case(INSTALL_CLI_WORD) {
        Some(TerminalLine::InstallCli)
    } else {
        None
    }
}

/// Runs a terminal line. The bar is closed by the caller.
pub fn run_terminal_line(model: &mut Model, line: TerminalLine) {
    match line {
        TerminalLine::Quit => model.quit = true,
        TerminalLine::InstallCli => install_cli(model),
    }
}

/// `install cli`: what the Connect screen's button does. On that screen the card shows
/// the answer; anywhere else a toast does (`answered`).
fn install_cli(model: &mut Model) {
    let c = &mut model.connect;
    if c.mounted {
        if c.installing_cli {
            return;
        }
        c.installing_cli = true;
        c.cli_error = None;
    }
    model.requests.push(HostRequest::InstallCli);
    model.dirty = true;
}

/// Does what the command says. `method` is the HTTP method the rule should match, when
/// the URL was picked from the suggestions (a suggestion stands for one method). Without
/// it the rule matches any method.
pub fn run_command(model: &mut Model, command: Command, method: Option<String>) {
    match command {
        Command::Capture { action } => capture(model, action),
        Command::Find { text } => {
            model.dirty |= model.ui.set_view(View::Capture);
            if !text.is_empty() {
                model.dirty |= model.ui.set_text_filter(|filter| {
                    filter.enabled = true;
                    filter.field = TextField::Any;
                    filter.op = TextOp::Contains;
                    filter.text = text;
                });
            }
            model.dirty |= model.ui.set_find_open(true);
            // The row's field takes the focus.
            model.focus_filter_text();
        }
        Command::Jump { id } => {
            if model.flows.by_id.contains_key(&id) {
                model.dirty |= model.ui.open_flow(id);
            } else {
                model.toast(format!("No flow #{id}"));
            }
        }
        Command::Mock { url, path } => match (url, path) {
            (None, _) => open_tool(model, RuleTool::Mock, None),
            (Some(url), None) => mock_from_capture(model, url, method),
            (Some(url), Some(path)) => mock_from_path(model, url, path, method),
        },
        Command::Redirect { url, to } => match (url, to) {
            (Some(url), Some(to)) => redirect(model, url, to, method),
            _ => open_tool(model, RuleTool::Redirect, None),
        },
        Command::Script { url } => match url {
            Some(url) => script(model, url, method),
            None => open_tool(model, RuleTool::Script, None),
        },
        // Scripting with its Store panel, at a key when one is given.
        Command::Store { key } => {
            open_tool(model, RuleTool::Script, None);
            crate::screens::script::store::open(model, key);
        }
        Command::ClearStore => {
            open_tool(model, RuleTool::Script, None);
            crate::screens::script::store::open(model, None);
            crate::screens::script::store::clear(model);
        }
        Command::Expose {
            port,
            host,
            host_port,
        } => match port {
            Some(port) => expose(model, port, host, host_port),
            None => open_tool(model, RuleTool::Expose, None),
        },
        // The pair panel picks a paired-only port, and offers to make one when there is
        // none.
        Command::Pair { port } => {
            model.dirty |= model.ui.open_tool_view(
                RuleToolView::Expose,
                ToolTarget {
                    pair: Some(PairRequest { port }),
                    ..ToolTarget::default()
                },
            );
        }
        Command::Diff { a, b } => model.diff_command(a, b),
        Command::Trace { text } => {
            model.dirty |= model.ui.set_trace_filter(|filter| filter.text = text);
            model.dirty |= model.ui.set_view(View::Trace);
        }
        Command::Connect { card } => {
            model.dirty |= model.ui.open_connect(card.map(connect_part));
        }
        Command::Skip { host } => match host {
            Some(host) => skip(model, host),
            None => model.dirty |= model.ui.open_connect(Some(ConnectPart::Skip)),
        },
        Command::Delegate { on } => delegate(model, on),
        Command::Settings => model.dirty |= model.ui.open_connect(Some(ConnectPart::Settings)),
        Command::Theme { theme } => model.set_theme(theme),
        Command::Layout { layout } => {
            model.dirty |= model.ui.set_detail_layout(detail_layout(layout));
        }
        Command::Sources => model.dirty |= model.ui.toggle_sources(),
        Command::Follow { on } => model.dirty |= model.ui.set_follow(on),
        Command::Update => model.check_for_update(),
    }
}

fn capture(model: &mut Model, action: CaptureAction) {
    model.dirty |= model.ui.set_view(View::Capture);
    match action {
        CaptureAction::Pause | CaptureAction::Resume => {
            let on = action == CaptureAction::Resume;
            model.requests.push(HostRequest::SetCapturing(on));
            model.dirty |= model.app.set_capturing(on);
        }
        // Clears the trace lines too: the engine keeps them with the flows.
        CaptureAction::Clear => model.requests.push(HostRequest::ClearFlows(None)),
        CaptureAction::Show => {}
    }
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
pub fn open_tool(model: &mut Model, tool: RuleTool, rule_id: Option<String>) {
    model.dirty |= model.ui.open_tool_view(
        tool_view(tool),
        ToolTarget {
            rule_id,
            ..ToolTarget::default()
        },
    );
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
    Mock(reroute_core::rules::MockRule),
    Redirect(reroute_core::rules::RedirectRule),
    Script(reroute_core::rules::ScriptRule),
    Expose(reroute_core::rules::ExposedPort),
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

/// `add_and_open`: saves a new rule first in its tool's list, switched on, with the
/// tool's own switch on too: a typed command is meant to apply. First, because the first
/// enabled rule that matches wins. Once the host has saved it, its tool opens at it and
/// the toast says what now happens (`answered`).
fn add_and_open(model: &mut Model, found: NewRule, message: String) {
    let Some(mut next) = model.app.rules.clone() else {
        return model.toast("The rules are not loaded yet");
    };
    let (tool, id) = (found.tool(), found.id().to_string());
    match found {
        NewRule::Mock(rule) => {
            next.mocks_enabled = true;
            next.mocks.insert(0, rule);
        }
        NewRule::Redirect(rule) => {
            next.redirects_enabled = true;
            next.redirects.insert(0, rule);
        }
        NewRule::Script(rule) => {
            next.scripts_enabled = true;
            next.scripts.insert(0, rule);
        }
        NewRule::Expose(rule) => {
            next.exposed_ports_enabled = true;
            next.exposed_ports.insert(0, rule);
        }
    }
    // Optimistic, as `AppModel::save_rules`: the list shows it at once.
    model.dirty |= model.app.set_rules(next.clone());
    let tag = model.rules.tag();
    model.requests.push(HostRequest::SaveRulesTagged(next, tag));
    model.command.waiting.push(Waiting::Saved {
        tool,
        id,
        message,
        tag,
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

fn mock_from_capture(model: &mut Model, url: String, method: Option<String>) {
    let mut rule = new_mock_rule(new_id());
    rule.matcher = matcher(&url, method);
    match newest_matching(&rule.matcher, &model.flows) {
        Some(flow) => {
            model.requests.push(HostRequest::GetFlow(flow));
            model
                .command
                .waiting
                .push(Waiting::MockDetail { flow, rule });
        }
        // Nothing captured for it yet: the file starts empty, to be written in the editor.
        None => write_mock_file(model, rule, String::new(), "an empty file, for now".into()),
    }
}

fn write_mock_file(
    model: &mut Model,
    rule: reroute_core::rules::MockRule,
    content: String,
    from: String,
) {
    let extension = extension_for(&content).to_string();
    model.requests.push(HostRequest::WriteMockFile(
        rule.id.clone(),
        content,
        extension,
    ));
    model.command.waiting.push(Waiting::MockFile { rule, from });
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

/// File or folder. A path ending in `/` is a folder; otherwise the file is read: one that
/// reads is a file, one the system says is a directory is a folder. A path that does not
/// exist yet is a file when its last part has an extension.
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
fn target_by_reading(path: String, read: &Result<String, String>) -> MockTarget {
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

fn mock_from_path(model: &mut Model, url: String, typed: String, method: Option<String>) {
    let path = expand_home(typed.trim());
    let mut rule = new_mock_rule(new_id());
    rule.matcher = matcher(&url, method);
    match folder_as_written(&path) {
        Some(folder) => mock_answers_from(model, rule, folder),
        None => {
            model.requests.push(HostRequest::ReadTextFile(path.clone()));
            model.command.waiting.push(Waiting::MockPath { path, rule });
        }
    }
}

fn mock_answers_from(
    model: &mut Model,
    mut rule: reroute_core::rules::MockRule,
    target: MockTarget,
) {
    let from = match &target {
        MockTarget::Directory { path } => format!("files in {path}"),
        MockTarget::File { path, .. } => path.clone(),
    };
    rule.target = target;
    let message = format!("Mock on: {} answers from {from}", described(&rule.matcher));
    add_and_open(model, NewRule::Mock(rule), message);
}

fn redirect(model: &mut Model, url: String, to: String, method: Option<String>) {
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
        return model.toast("Say where to send the requests: a host, host:port or a URL");
    }
    let message = format!("Redirect on: {} → {text}", described(&rule.matcher));
    add_and_open(model, NewRule::Redirect(rule), message);
}

fn script(model: &mut Model, url: String, method: Option<String>) {
    let mut rule = new_script_rule(new_id());
    rule.matcher = matcher(&url, method);
    let message = format!(
        "Script on: {} runs the starter script",
        described(&rule.matcher)
    );
    add_and_open(model, NewRule::Script(rule), message);
}

fn expose(model: &mut Model, port: u16, host: Option<String>, host_port: Option<u16>) {
    if model
        .app
        .status
        .as_ref()
        .is_some_and(|status| status.engine.port == port)
    {
        return model.toast(format!("Port {port} is used by the proxy itself"));
    }
    let taken = model.app.rules.as_ref().and_then(|rules| {
        rules
            .exposed_ports
            .iter()
            .find(|rule| rule.local_port == port)
            .map(|rule| rule.enabled)
    });
    if let Some(enabled) = taken {
        let off = if enabled { "" } else { " (switched off)" };
        return model.toast(format!("Port {port} is already exposed{off}"));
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
    add_and_open(model, NewRule::Expose(rule), message);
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

fn skip(model: &mut Model, typed: String) {
    let name = skipped_name(&typed);
    let Some(settings) = model.app.settings.clone() else {
        return model.toast("The settings are not loaded yet");
    };
    if settings.ssl_exclude.contains(&name) {
        return model.toast(format!("{name} is already skipped"));
    }
    let mut next = settings;
    next.ssl_exclude.push(name.clone());
    model.requests.push(HostRequest::SaveSettings(next));
    model.command.waiting.push(Waiting::Skipped { name });
}

/// commands.ts `delegate`: switches the endpoint and says where agents connect. The
/// endpoint's status is read first when it was not yet.
fn delegate(model: &mut Model, on: bool) {
    match &model.app.mcp {
        None => {
            model.requests.push(HostRequest::GetMcpStatus);
            model.command.waiting.push(Waiting::DelegateLoad { on });
        }
        Some(mcp) => {
            let port = mcp.port;
            save_mcp_prefs(model, on, port);
        }
    }
}

fn save_mcp_prefs(model: &mut Model, on: bool, port: u16) {
    model
        .requests
        .push(HostRequest::SaveMcpPrefs(McpPrefs { enabled: on, port }));
    model.command.waiting.push(Waiting::DelegateSave { on });
}

// ---------------------------------------------------------------- answers

/// A host answer, for the commands waiting for it. Called by `Model::apply_host` before
/// the model takes the answer itself.
pub fn answered(model: &mut Model, result: &HostResult) {
    // `install cli`, or the Connect screen's button pressed before the screen was left:
    // with the screen gone, a toast says how it went, in the card's words.
    if let HostResult::CliInstalled(installed) = result {
        if !model.connect.mounted {
            match installed {
                Ok(path) => model.toast(format!("Installed {path}")),
                Err(error) => model.toast(format!("Could not install: {error}")),
            }
        }
        return;
    }
    if model.command.waiting.is_empty() {
        return;
    }
    match result {
        HostResult::FlowDetail { id, detail } => {
            let id = *id;
            let Some(Waiting::MockDetail { rule, .. }) = model
                .command
                .take(|w| matches!(w, Waiting::MockDetail { flow, .. } if *flow == id))
            else {
                return;
            };
            let answered = detail
                .as_deref()
                .filter(|detail| detail.summary.status.is_some());
            let content = answered.map(to_http_message).unwrap_or_default();
            let from = match answered {
                Some(detail) => format!("the answer of #{}", detail.summary.id),
                None => "an empty file, for now".to_string(),
            };
            write_mock_file(model, rule, content, from);
        }
        HostResult::MockFileWritten(written) => {
            let Some(Waiting::MockFile { mut rule, from }) = model
                .command
                .take(|w| matches!(w, Waiting::MockFile { .. }))
            else {
                return;
            };
            match written {
                Ok(path) => {
                    rule.target = MockTarget::File {
                        path: path.clone(),
                        managed: true,
                    };
                    let message =
                        format!("Mock on: {} answers with {from}", described(&rule.matcher));
                    add_and_open(model, NewRule::Mock(rule), message);
                }
                Err(error) => model.toast(format!("Could not save the mock's file: {error}")),
            }
        }
        HostResult::TextFile { path, result } => {
            let Some(Waiting::MockPath { path, rule }) = model
                .command
                .take(|w| matches!(w, Waiting::MockPath { path: p, .. } if p == path))
            else {
                return;
            };
            let target = target_by_reading(path, result);
            mock_answers_from(model, rule, target);
        }
        HostResult::RulesSavedTagged(tag, saved) => {
            let Some(Waiting::Saved {
                tool, id, message, ..
            }) = model
                .command
                .take(|w| matches!(w, Waiting::Saved { tag: t, .. } if t == tag))
            else {
                return;
            };
            // A failed save is reported by the model, which reads the rules back; the
            // rule is not there, and nothing opens.
            let kept = model
                .app
                .rules
                .as_ref()
                .is_some_and(|rules| has_rule(rules, &id));
            if saved.is_ok() && kept {
                open_tool(model, tool, Some(id));
                model.toast(message);
            }
        }
        HostResult::SettingsSaved { settings, result } => {
            let Some(Waiting::Skipped { name }) =
                model.command.take(|w| matches!(w, Waiting::Skipped { .. }))
            else {
                return;
            };
            // A failed save is reported by the model and leaves the settings as they were.
            if result.is_ok() && settings.ssl_exclude.contains(&name) {
                model.toast(format!("{name} is skipped: left encrypted from now on"));
            }
        }
        HostResult::McpStatus(status) => {
            let Some(Waiting::DelegateLoad { on }) = model
                .command
                .take(|w| matches!(w, Waiting::DelegateLoad { .. }))
            else {
                return;
            };
            match status {
                Ok(status) => save_mcp_prefs(model, on, status.port),
                Err(error) => model.toast(error.clone()),
            }
        }
        HostResult::McpPrefsSaved(saved) => {
            let Some(Waiting::DelegateSave { on }) = model
                .command
                .take(|w| matches!(w, Waiting::DelegateSave { .. }))
            else {
                return;
            };
            let message = match saved {
                Err(error) => error.clone(),
                Ok(_) if !on => "AI agents: off".to_string(),
                Ok(status) => match &status.error {
                    Some(error) => format!("AI agents could not start: {error}"),
                    None if status.running => format!("AI agents connect at {}", status.url),
                    None => "AI agents: not running".to_string(),
                },
            };
            model.toast(message);
        }
        _ => {}
    }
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

/// ⌥S, ⌥R, ⌥W, ⌥D (the frame's `flow_verb`): the verb for the focused flow. Flows and
/// trace lines share one id sequence, and only a flow has these verbs.
pub fn flow_verb(model: &mut Model, verb: FlowVerb) {
    if model.ui.dialog.is_some() || model.ui.command_open {
        return;
    }
    let Some(id) = model
        .ui
        .focused_id
        .filter(|id| model.flows.by_id.contains_key(id))
    else {
        return;
    };
    run_flow_verb(model, verb, id);
}

/// Runs a flow verb on a flow (App.tsx `FLOW_KEYS`): a new rule from it, opened on its
/// tool's screen and not saved yet; or Diff with its answer.
pub fn run_flow_verb(model: &mut Model, verb: FlowVerb, id: u64) {
    match verb {
        // The mock takes the flow's captured answer, which the host is asked for first.
        FlowVerb::Mock => flow_table::run_command(model, FlowCommand::Verb(RowVerb::Mock, id)),
        FlowVerb::Redirect => {
            flow_table::run_command(model, FlowCommand::Verb(RowVerb::Redirect, id))
        }
        FlowVerb::Script => flow_table::run_command(model, FlowCommand::Verb(RowVerb::Script, id)),
        FlowVerb::Diff => diff_with(model, id),
    }
}

/// `diff with…` on one flow: its answer goes on the left side and Diff opens, waiting
/// for the other side. With exactly two flows selected in the table, those two are
/// compared (`diffWith`).
pub fn diff_with(model: &mut Model, id: u64) {
    if let [a, b] = model.ui.selected() {
        let ids = [*a, *b];
        return model.diff_flows(ids, ComparePart::Response);
    }
    if !model.flows.by_id.contains_key(&id) {
        return model.toast(format!("Flow #{id} is no longer captured"));
    }
    model.diff_load_flow(Side::Left, id, ComparePart::Response);
    model.dirty |= model.ui.set_view(View::Diff);
}

#[cfg(test)]
pub(crate) mod tests;
