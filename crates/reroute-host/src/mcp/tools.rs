//! The tools an agent can call. Each one answers with compact JSON text.
//!
//! Reading tools go straight to the engine. Writing tools go through [`Core`], the same
//! path the window's commands take, and then tell the window what changed.

use super::view::{self, FlowFilter, RuleKind, TraceLineFilter};
use super::{Change, Notify};
use crate::core::Core;
use reroute_core::flow::{FlowEvent, FlowState, FlowSummary};
use reroute_core::pipeline::{INTERNAL_HOST, TRACE_PATH};
use reroute_core::rules::matcher::{CompiledMatcher, Matcher};
use reroute_core::rules::{ExposedPort, MockRule, MockTarget, RedirectRule, ScriptRule};
use reroute_core::SearchScope;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ServerHandler};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

const DEFAULT_LIST_LIMIT: usize = 50;
const MAX_LIST_LIMIT: usize = 500;
const DEFAULT_BODY_CHARS: usize = 20_000;
const MAX_BODY_CHARS: usize = 200_000;
const DEFAULT_WAIT: u64 = 30;
const MAX_WAIT: u64 = 120;
const DEFAULT_LOG_LIMIT: usize = 200;
const MAX_TRACE_LINE_LIMIT: usize = 2000;
const MAX_TRACE_LIMIT: usize = 1000;

/// The name agents list the server under. Their configs refer to it by the address.
const SERVER_NAME: &str = "reroute";

const INSTRUCTIONS: &str = "\
Reroute is an HTTP(S) debugging proxy running on this Mac. These tools read the traffic it has captured and change how it answers requests. A captured request with its response is a flow.

- Start with get_status: it gives the proxy address, the path of the root certificate and the id of the newest captured flow.
- To capture traffic of your own, send it through the proxy, for example: curl -x http://127.0.0.1:<port> --cacert <caCertPath> https://example.com. Apps and devices the user has pointed at the proxy show up on their own.
- list_flows and search_flows return short rows; get_flow returns one flow with its headers and bodies.
- To see what an action causes: take lastFlowId from get_status, trigger the action, then call wait_for_flows with afterId.
- To see what the app's own code does around its requests, add temporary trace lines to it. A trace line is one HTTP request to traceUrl from get_status (code on this Mac) or to http://reroute.gate/trace (an app or page whose traffic goes through the proxy; https works too): plain text as the body, or JSON {\"message\", \"level\", \"tag\", \"data\"}. For example fetch('http://reroute.gate/trace', {method: 'POST', body: JSON.stringify({message: 'flag checked', tag: 'flags', data: {enabled}})}) or curl -d 'reached checkout' <traceUrl>. Take lastFlowId, run the app, then call get_trace with afterId: it returns the trace lines and the flows in the order they happened. Remove the trace lines from the code when you are done.
- A mock answers a request from saved content, a redirect sends it to another server, a script changes the request or response in JavaScript, and an exposed port forwards a local port to a remote host (or, with anyDomain, to whichever server the request names at the start of its path). The first enabled rule that matches a request wins; a rule you create is put first.
- Flows carry the client that sent them: a program on this Mac by name, a phone or another machine by its IP address. Pass `client` to list_flows, search_flows or wait_for_flows to follow one device.
- Rules stay in place until removed, and the user sees them in the app. Remove the ones you only needed for a test.
- Scripts keep values between calls in the script store (reroute.store in their code: tokens, counters, flags), which survives restarts. get_store reads it, set_store_key and delete_store_key change it; the user sees it in the Store panel of the Scripting screen.
- Captured traffic can hold credentials such as tokens and cookies. Do not send them anywhere they were not already going.";

type ToolResult = Result<String, String>;

fn to_json<T: Serialize>(value: &T) -> ToolResult {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- arguments

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ListFlowsArgs {
    #[serde(flatten)]
    filter: FlowFilter,
    /// How many flows to return, newest first. Default 50, at most 500.
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetFlowArgs {
    /// The flow's id, from list_flows, search_flows or wait_for_flows.
    id: u64,
    /// Set to false to get the headers without the bodies.
    bodies: Option<bool>,
    /// How many characters of each body to return. Default 20000, at most 200000.
    max_body_chars: Option<usize>,
    /// Where in the bodies to start, in characters. Use it with hasMore to read a long body in pages.
    body_offset: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchFlowsArgs {
    /// Text to look for, case-insensitively. Bodies are searched decompressed.
    query: String,
    /// Where to look. Default "any": URL, headers and bodies of request and response.
    scope: Option<SearchScope>,
    /// How many flows to return, newest first. Default 50, at most 500.
    limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct WaitForFlowsArgs {
    #[serde(flatten)]
    filter: FlowFilter,
    /// How many finished flows to wait for. Default 1.
    count: Option<usize>,
    /// How long to wait. Default 30, at most 120.
    timeout_seconds: Option<u64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptLogsArgs {
    /// Only entries with a sequence number above this one. Default 0: everything kept.
    after: Option<u64>,
    /// How many entries to return, the newest ones. Default 200.
    limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ListTraceLinesArgs {
    #[serde(flatten)]
    filter: TraceLineFilter,
    /// How many trace lines to return, the newest ones. Default 200, at most 2000.
    limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TraceArgs {
    /// Only trace lines and flows with an id above this one. Pass the lastFlowId you noted before running the app.
    after_id: Option<u64>,
    /// How many entries to return, the newest ones. Default 200, at most 1000.
    limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetCapturingArgs {
    /// False pauses recording; traffic keeps flowing through the proxy either way.
    capturing: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ClearFlowsArgs {
    /// The flows and trace lines to remove. Leave out to remove all captured traffic and all trace lines.
    ids: Option<Vec<u64>>,
}

/// A mock as an agent writes it: the response can be given inline.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MockArgs {
    /// Leave out to create a rule; give an existing rule's id to replace it.
    #[serde(default)]
    id: String,
    /// Shown in the rule list. Defaults to the URL pattern.
    #[serde(default)]
    name: String,
    /// Default true for a new rule; an existing rule keeps its state.
    enabled: Option<bool>,
    matcher: Matcher,
    /// Wait this long before answering, in milliseconds.
    #[serde(default)]
    delay_ms: u64,
    /// The response to serve, kept in a file Reroute manages. Either a plain body (the
    /// content type follows the content: JSON, HTML, XML or text; the status is 200) or a
    /// full HTTP message: a status line such as "HTTP/1.1 404 Not Found", header lines, a
    /// blank line, then the body.
    content: Option<String>,
    /// Serve this existing file instead (absolute path). Same two formats as `content`.
    file_path: Option<String>,
    /// Serve files from this directory instead (absolute path): the part of the request
    /// path after the pattern's fixed prefix is looked up inside it.
    directory_path: Option<String>,
}

/// A rule as an agent writes it. Without `enabled`, a new rule is switched on and an
/// existing one keeps its state.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RuleArgs<R> {
    /// Default true for a new rule; an existing rule keeps its state.
    enabled: Option<bool>,
    #[serde(flatten)]
    rule: R,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRuleArgs {
    kind: RuleKind,
    id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetRuleEnabledArgs {
    kind: RuleKind,
    /// The rule to switch. Leave out to switch the whole kind (all rules of this kind) on or off.
    id: Option<String>,
    enabled: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct GetStoreArgs {
    /// Only the keys that start with this text, such as "session:" or "shared.". Leave out for every key.
    prefix: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetStoreKeyArgs {
    /// The key, at most 256 bytes. Scripts read it with reroute.store.get(key).
    key: String,
    /// Any JSON value: a string, number, boolean, array or object. At most 256 KB.
    value: Value,
    /// Seconds until the key expires. Leave out to keep it until it is deleted.
    ttl: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteStoreKeyArgs {
    key: String,
}

// ---------------------------------------------------------------- rules

/// What the four kinds of rule have in common.
trait RuleEntry: Clone {
    fn id(&self) -> &str;
    fn set_id(&mut self, id: String);
    fn name(&self) -> &str;
    fn set_name(&mut self, name: String);
    fn enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
}

macro_rules! rule_entry {
    ($($rule:ty),*) => {$(
        impl RuleEntry for $rule {
            fn id(&self) -> &str {
                &self.id
            }
            fn set_id(&mut self, id: String) {
                self.id = id;
            }
            fn name(&self) -> &str {
                &self.name
            }
            fn set_name(&mut self, name: String) {
                self.name = name;
            }
            fn enabled(&self) -> bool {
                self.enabled
            }
            fn set_enabled(&mut self, enabled: bool) {
                self.enabled = enabled;
            }
        }
    )*};
}
rule_entry!(MockRule, RedirectRule, ExposedPort, ScriptRule);

/// A short id in the shape the window uses for its own rules: 12 hex characters.
fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.finalize()[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn no_such_rule(id: &str) -> String {
    format!("There is no rule with id \"{id}\" of this kind. Use get_rules to see the rules, or leave the id out to create one.")
}

/// Puts a rule into its list and returns it as stored, and whether it is new. A rule
/// without an id is new and goes first, so it wins over older rules matching the same
/// request. A rule with an id replaces the one that has it.
fn place<R: RuleEntry>(
    list: &mut Vec<R>,
    mut rule: R,
    enabled: Option<bool>,
    fallback_name: &str,
) -> Result<(R, bool), String> {
    let id = rule.id().trim().to_string();
    if id.is_empty() {
        rule.set_id(new_id());
        rule.set_enabled(enabled.unwrap_or(true));
        if rule.name().trim().is_empty() {
            rule.set_name(fallback_name.to_string());
        }
        list.insert(0, rule.clone());
        return Ok((rule, true));
    }
    let existing = list
        .iter_mut()
        .find(|r| r.id() == id)
        .ok_or_else(|| no_such_rule(&id))?;
    rule.set_id(id);
    rule.set_enabled(enabled.unwrap_or(existing.enabled()));
    if rule.name().trim().is_empty() {
        rule.set_name(existing.name().to_string());
    }
    *existing = rule.clone();
    Ok((rule, false))
}

fn remove<R: RuleEntry>(list: &mut Vec<R>, id: &str) -> Result<(), String> {
    let before = list.len();
    list.retain(|rule| rule.id() != id);
    if list.len() == before {
        return Err(no_such_rule(id));
    }
    Ok(())
}

fn switch<R: RuleEntry>(list: &mut [R], id: &str, enabled: bool) -> Result<(), String> {
    list.iter_mut()
        .find(|rule| rule.id() == id)
        .ok_or_else(|| no_such_rule(id))?
        .set_enabled(enabled);
    Ok(())
}

/// Checks a URL matcher and tidies its method ("" and "any" become "ANY").
fn checked_matcher(mut matcher: Matcher) -> Result<Matcher, String> {
    matcher.url = matcher.url.trim().to_string();
    if matcher.url.is_empty() {
        return Err("matcher.url is required: the URL pattern this rule applies to".to_string());
    }
    let method = matcher.method.trim();
    matcher.method = if method.is_empty() || method.eq_ignore_ascii_case("any") {
        "ANY".to_string()
    } else {
        method.to_ascii_uppercase()
    };
    if !CompiledMatcher::new(&matcher).is_usable() {
        return Err(format!(
            "matcher.url \"{}\" is not a valid pattern for this mode",
            matcher.url
        ));
    }
    Ok(matcher)
}

/// File extension for managed mock content; a plain body gets its content type from it.
/// Mirrors `extensionFor` in `src/features/drafts.ts`.
fn extension_for(content: &str) -> &'static str {
    let head = content.trim_start();
    let lower = head.get(..15).unwrap_or(head).to_ascii_lowercase();
    if head.starts_with("HTTP/") {
        "http"
    } else if head.starts_with('{') || head.starts_with('[') {
        "json"
    } else if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        "html"
    } else if head.starts_with('<') {
        "xml"
    } else {
        "txt"
    }
}

// ---------------------------------------------------------------- the server

#[derive(Clone)]
pub struct RerouteTools {
    core: Core,
    notify: Notify,
}

impl RerouteTools {
    pub fn new(core: Core, notify: Notify) -> Self {
        Self { core, notify }
    }

    fn store(&self) -> &Arc<reroute_core::store::FlowStore> {
        self.core.engine.store()
    }

    /// Saves the edited rules and tells the window.
    async fn commit(
        &self,
        edit: crate::core::RulesEdit<'_>,
    ) -> Result<crate::core::ProxyStatus, String> {
        let (rules, status) = edit.commit().await?;
        (self.notify)(Change::Rules {
            rules,
            status: status.clone(),
        });
        Ok(status)
    }
}

#[tool_router]
impl RerouteTools {
    #[tool(
        description = "Reroute's state: whether the proxy is running and on which port, whether it is recording, how many flows and trace lines are captured, the id of the newest one (lastFlowId), the root certificate's path, where an app sends its trace lines (traceUrl, traceUrlViaProxy), and how many rules of each kind exist.",
        annotations(title = "Proxy status", read_only_hint = true)
    )]
    async fn get_status(&self) -> ToolResult {
        let status = self.core.status().await;
        let rules = self.core.engine.rules().await;
        let mut out = serde_json::to_value(&status).map_err(|e| e.to_string())?;
        out["proxyUrl"] = json!(format!("http://127.0.0.1:{}", status.engine.port));
        out["caCertPath"] = json!(self.core.engine.ca().cert_path.to_string_lossy());
        out["flowCount"] = json!(self.store().len());
        out["lastFlowId"] = json!(self.store().last_id());
        out["traceLineCount"] = json!(self.store().trace_line_count());
        out["acceptTraceLines"] = json!(self.core.engine.settings().await.accept_trace_lines);
        out["traceUrl"] = json!(format!(
            "http://127.0.0.1:{}{TRACE_PATH}",
            status.engine.port
        ));
        out["traceUrlViaProxy"] = json!(format!("http://{INTERNAL_HOST}{TRACE_PATH}"));
        out["rules"] = json!({
            "mocks": { "enabled": rules.mocks_enabled, "count": rules.mocks.len() },
            "redirects": { "enabled": rules.redirects_enabled, "count": rules.redirects.len() },
            "exposedPorts": { "enabled": rules.exposed_ports_enabled, "count": rules.exposed_ports.len() },
            "scripts": { "enabled": rules.scripts_enabled, "count": rules.scripts.len() },
        });
        to_json(&out)
    }

    #[tool(
        description = "Lists captured flows, newest first, as short rows (id, method, URL, status, timing, sizes). Narrow the list with the filters; use get_flow for headers and bodies.",
        annotations(title = "List captured flows", read_only_hint = true)
    )]
    async fn list_flows(&self, Parameters(args): Parameters<ListFlowsArgs>) -> ToolResult {
        let matching = args.filter.compile()?;
        let limit = args
            .limit
            .unwrap_or(DEFAULT_LIST_LIMIT)
            .clamp(1, MAX_LIST_LIMIT);
        let flows = self.store().snapshot();
        let (picked, matched) = view::newest_matching(&flows, &matching, limit);
        let rows: Vec<view::FlowRow<'_>> = picked.into_iter().map(view::FlowRow::from).collect();
        to_json(
            &json!({ "captured": flows.len(), "matched": matched, "returned": rows.len(), "flows": rows }),
        )
    }

    #[tool(
        description = "One captured flow in full: request and response headers, and the bodies as decoded text. Long bodies come in pages: when a body has hasMore, call again with bodyOffset. Binary bodies are reported by size only.",
        annotations(title = "Get one flow", read_only_hint = true)
    )]
    async fn get_flow(&self, Parameters(args): Parameters<GetFlowArgs>) -> ToolResult {
        let store = Arc::clone(self.store());
        let id = args.id;
        // Bodies are decompressed here, which is too slow for an async worker.
        let detail = tokio::task::spawn_blocking(move || store.detail(id))
            .await
            .map_err(|e| e.to_string())?;
        let detail = detail.ok_or_else(|| format!("There is no captured flow with id {id}. It may have been cleared, or dropped to make room for newer ones."))?;
        let max_chars = args
            .max_body_chars
            .unwrap_or(DEFAULT_BODY_CHARS)
            .clamp(1, MAX_BODY_CHARS);
        to_json(&view::detail(
            &detail,
            args.bodies.unwrap_or(true),
            args.body_offset.unwrap_or(0),
            max_chars,
        ))
    }

    #[tool(
        description = "Full-text search over captured traffic: finds flows whose URL, headers or bodies contain the text. Returns short rows, newest first.",
        annotations(title = "Search captured flows", read_only_hint = true)
    )]
    async fn search_flows(&self, Parameters(args): Parameters<SearchFlowsArgs>) -> ToolResult {
        if args.query.trim().is_empty() {
            return Err("query is required: the text to look for".to_string());
        }
        let limit = args
            .limit
            .unwrap_or(DEFAULT_LIST_LIMIT)
            .clamp(1, MAX_LIST_LIMIT);
        let scope = args.scope.unwrap_or(SearchScope::Any);
        let store = Arc::clone(self.store());
        let query = args.query;
        let ids: HashSet<u64> = tokio::task::spawn_blocking(move || store.search(&query, scope))
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect();
        let flows = self.store().snapshot();
        let rows: Vec<view::FlowRow<'_>> = flows
            .iter()
            .rev()
            .filter(|flow| ids.contains(&flow.id))
            .take(limit)
            .map(view::FlowRow::from)
            .collect();
        to_json(&json!({ "matched": ids.len(), "returned": rows.len(), "flows": rows }))
    }

    #[tool(
        description = "Waits until flows matching the filters have finished, then returns them as short rows, oldest first. Without afterId only flows captured from now on count; pass the lastFlowId you noted before triggering an action to also catch flows that already arrived. Returns timedOut: true with whatever matched when the time runs out.",
        annotations(title = "Wait for flows", read_only_hint = true)
    )]
    async fn wait_for_flows(&self, Parameters(args): Parameters<WaitForFlowsArgs>) -> ToolResult {
        let store = Arc::clone(self.store());
        let mut matching = args.filter.compile()?;
        let wanted = args.count.unwrap_or(1).clamp(1, MAX_LIST_LIMIT);
        let deadline = Instant::now()
            + Duration::from_secs(
                args.timeout_seconds
                    .unwrap_or(DEFAULT_WAIT)
                    .clamp(1, MAX_WAIT),
            );
        if args.filter.after_id.is_none() {
            matching.set_after_id(store.last_id());
        }

        let finished =
            |flow: &FlowSummary| flow.state != FlowState::Pending && matching.accepts(flow);
        let collect = || -> BTreeMap<u64, FlowSummary> {
            store
                .snapshot()
                .into_iter()
                .filter(|flow| finished(flow))
                .map(|flow| (flow.id, flow))
                .collect()
        };

        // Subscribe before looking so nothing falls in between.
        let mut events = store.subscribe();
        let mut done = collect();
        let mut timed_out = false;
        while done.len() < wanted {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Err(_) => {
                    timed_out = true;
                    break;
                }
                Ok(Ok(FlowEvent::Upsert { flows })) => {
                    for flow in flows.into_iter().filter(|flow| finished(flow)) {
                        done.insert(flow.id, flow);
                    }
                }
                Ok(Ok(FlowEvent::Removed { ids })) => ids.iter().for_each(|id| {
                    done.remove(id);
                }),
                Ok(Ok(FlowEvent::Cleared)) => done.clear(),
                Ok(Ok(FlowEvent::TraceLines { .. })) => {}
                // Events were dropped under load: look at the full state again.
                Ok(Err(RecvError::Lagged(_))) => done = collect(),
                Ok(Err(RecvError::Closed)) => break,
            }
        }
        let flows: Vec<FlowSummary> = done.into_values().collect();
        let last = flows
            .last()
            .map(|flow| flow.id)
            .unwrap_or(matching.after_id());
        to_json(
            &json!({ "timedOut": timed_out, "returned": flows.len(), "lastFlowId": last, "flows": view::rows(&flows) }),
        )
    }

    #[tool(
        description = "All rules (mocks, redirects, exposed ports, scripts) with their ids, and whether each kind is switched on.",
        annotations(title = "Get rules", read_only_hint = true)
    )]
    async fn get_rules(&self) -> ToolResult {
        to_json(&self.core.engine.rules().await)
    }

    #[tool(
        description = "Console output of scripts: console.log/info/warn/error calls and errors thrown, each with the rule, the phase (request or response) and the URL. Pass the last seq you saw as `after` to get only newer entries.",
        name = "get_script_logs",
        annotations(title = "Get script logs", read_only_hint = true)
    )]
    async fn get_script_logs(&self, Parameters(args): Parameters<ScriptLogsArgs>) -> ToolResult {
        let mut entries = self.core.engine.script_logs(args.after.unwrap_or(0));
        let limit = args.limit.unwrap_or(DEFAULT_LOG_LIMIT).clamp(1, 2000);
        let skipped = entries.len().saturating_sub(limit);
        entries.drain(..skipped);
        to_json(&json!({ "skippedOlder": skipped, "entries": entries }))
    }

    #[tool(
        description = "Trace lines the app being debugged sent to Reroute (see the server instructions for how code sends one), oldest first: id, time, level, tag, message and data. Narrow the list with the filters. To see them among the flows they belong to, use get_trace.",
        name = "list_trace_lines",
        annotations(title = "List trace lines", read_only_hint = true)
    )]
    async fn list_trace_lines(
        &self,
        Parameters(args): Parameters<ListTraceLinesArgs>,
    ) -> ToolResult {
        let matching = args.filter.compile()?;
        let lines = self.store().trace_lines();
        let matched: Vec<view::TraceLineRow<'_>> = lines
            .iter()
            .filter(|line| matching.accepts(line))
            .map(view::TraceLineRow::from)
            .collect();
        let (rows, skipped) = view::newest(
            matched,
            args.limit
                .unwrap_or(DEFAULT_LOG_LIMIT)
                .clamp(1, MAX_TRACE_LINE_LIMIT),
        );
        to_json(
            &json!({ "kept": lines.len(), "skippedOlder": skipped, "returned": rows.len(), "lines": rows }),
        )
    }

    #[tool(
        description = "Trace lines and captured flows together, in the order they happened (oldest first). Each entry has kind \"line\" (a trace line) or \"flow\" (a flow); trace lines are the rows of list_trace_lines and flows the short rows of list_flows, so use get_flow for headers and bodies. Pass the lastFlowId you noted before running the app as afterId to get only what happened since; pass the returned lastId next time to continue.",
        name = "get_trace",
        annotations(title = "Trace lines and flows in order", read_only_hint = true)
    )]
    async fn get_trace(&self, Parameters(args): Parameters<TraceArgs>) -> ToolResult {
        let after_id = args.after_id.unwrap_or(0);
        let flows = self.store().snapshot();
        let lines = self.store().trace_lines();
        let (rows, skipped) = view::newest(
            view::trace(&flows, &lines, after_id),
            args.limit
                .unwrap_or(DEFAULT_LOG_LIMIT)
                .clamp(1, MAX_TRACE_LIMIT),
        );
        let last = rows.last().map(view::TraceRow::id).unwrap_or(after_id);
        to_json(
            &json!({ "skippedOlder": skipped, "returned": rows.len(), "lastId": last, "entries": rows }),
        )
    }

    #[tool(
        description = "Pauses or resumes recording. While paused, traffic still passes through the proxy and rules still apply; it is just not added to the list.",
        annotations(
            title = "Pause or resume capture",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_capturing(&self, Parameters(args): Parameters<SetCapturingArgs>) -> ToolResult {
        self.store().set_capturing(args.capturing);
        (self.notify)(Change::Capturing(args.capturing));
        to_json(&json!({ "capturing": args.capturing }))
    }

    #[tool(
        description = "Removes captured flows and trace lines from the list: the given ids, or everything when ids is left out. This cannot be undone; the user loses them in the app too.",
        annotations(
            title = "Clear captured flows",
            read_only_hint = false,
            destructive_hint = true
        )
    )]
    async fn clear_flows(&self, Parameters(args): Parameters<ClearFlowsArgs>) -> ToolResult {
        let count = || (self.store().len(), self.store().trace_line_count());
        let before = count();
        self.store().clear(args.ids);
        let left = count();
        to_json(
            &json!({ "removed": (before.0 + before.1).saturating_sub(left.0 + left.1), "captured": left.0, "traceLines": left.1 }),
        )
    }

    #[tool(
        description = "Creates or replaces a mock: matching requests are answered from local content instead of the server. Give the response as `content`, or point at a file or directory. Leave `id` out to create; with an `id` the rule is replaced as a whole (the target is kept when none is given).",
        name = "save_mock",
        annotations(
            title = "Save a mock",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn save_mock(&self, Parameters(args): Parameters<MockArgs>) -> ToolResult {
        let matcher = checked_matcher(args.matcher)?;
        let given = [
            args.content.is_some(),
            args.file_path.is_some(),
            args.directory_path.is_some(),
        ]
        .iter()
        .filter(|given| **given)
        .count();
        if given > 1 {
            return Err("Give only one of content, filePath and directoryPath".to_string());
        }

        let mut edit = self.core.edit_rules().await;
        let id = args.id.trim().to_string();
        let existing = edit.rules.mocks.iter().find(|rule| rule.id == id).cloned();
        if !id.is_empty() && existing.is_none() {
            return Err(no_such_rule(&id));
        }
        // The managed file is named after the rule, so a new rule needs its id now.
        let rule_id = if id.is_empty() { new_id() } else { id };

        let target = if let Some(content) = &args.content {
            let path = self
                .core
                .write_mock_file(&rule_id, content, extension_for(content))
                .await?;
            MockTarget::File {
                path,
                managed: true,
            }
        } else if let Some(path) = args.file_path.as_deref().map(str::trim) {
            if !std::path::Path::new(path).is_file() {
                return Err(format!("filePath \"{path}\" is not an existing file"));
            }
            MockTarget::File {
                path: path.to_string(),
                managed: false,
            }
        } else if let Some(path) = args.directory_path.as_deref().map(str::trim) {
            if !std::path::Path::new(path).is_dir() {
                return Err(format!(
                    "directoryPath \"{path}\" is not an existing directory"
                ));
            }
            MockTarget::Directory {
                path: path.to_string(),
            }
        } else {
            match &existing {
                Some(rule) => rule.target.clone(),
                None => {
                    return Err("A new mock needs content, filePath or directoryPath".to_string())
                }
            }
        };

        let created = existing.is_none();
        let name = match (args.name.trim(), &existing) {
            ("", Some(rule)) => rule.name.clone(),
            ("", None) => matcher.url.clone(),
            (name, _) => name.to_string(),
        };
        let enabled = args
            .enabled
            .unwrap_or(existing.as_ref().is_none_or(|rule| rule.enabled));
        let rule = MockRule {
            id: rule_id,
            name,
            enabled,
            matcher,
            delay_ms: args.delay_ms,
            target,
        };
        match edit.rules.mocks.iter_mut().find(|r| r.id == rule.id) {
            Some(slot) => *slot = rule.clone(),
            None => edit.rules.mocks.insert(0, rule.clone()),
        }
        self.commit(edit).await?;
        to_json(&json!({ "created": created, "rule": rule }))
    }

    #[tool(
        description = "Creates or replaces a redirect: matching requests are sent to a different scheme, host, port, path or query; empty fields keep the original value. When the matcher covers everything below a path (its URL ends in `*`, or includeSubpaths is set), toPath replaces that path and the rest of the request path is kept: `/v1/*` with toPath `/v2/` sends `/v1/users` to `/v2/users`. Leave `id` out to create; with an `id` the rule is replaced as a whole.",
        name = "save_redirect",
        annotations(
            title = "Save a redirect",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn save_redirect(
        &self,
        Parameters(args): Parameters<RuleArgs<RedirectRule>>,
    ) -> ToolResult {
        let mut rule = args.rule;
        rule.matcher = checked_matcher(rule.matcher)?;
        if rule.to_scheme.trim().is_empty()
            && rule.to_host.trim().is_empty()
            && rule.to_port.is_none()
            && rule.to_path.trim().is_empty()
            && rule.to_query.trim().is_empty()
        {
            return Err("Give at least one of toScheme, toHost, toPort, toPath and toQuery: the rule would change nothing".to_string());
        }
        let fallback_name = rule.matcher.url.clone();
        let mut edit = self.core.edit_rules().await;
        let (rule, created) = place(
            &mut edit.rules.redirects,
            rule,
            args.enabled,
            &fallback_name,
        )?;
        self.commit(edit).await?;
        to_json(&json!({ "created": created, "rule": rule }))
    }

    #[tool(
        description = "Creates or replaces a script: JavaScript that changes matching traffic. Define `async function onRequest(context, url, request)` returning the request (fields: method, scheme, host, port, path, queries, headers, body) and/or `async function onResponse(context, url, request, response)` returning the response (fields: statusCode, headers, body, or bodyFilePath to answer with a file). JSON and form bodies are objects, other text is a string. Set runOnRequest / runOnResponse for the functions to call; answerWithoutServer skips the server and lets onResponse build the whole answer from an empty 200. reroute.store (get, set, update, increment, delete, keys, clear) keeps values between calls and across restarts; context.sharedState is deprecated. console output and errors go to get_script_logs. No network, timers or imports; a call is stopped after 5 seconds. Leave `id` out to create; with an `id` the rule is replaced as a whole.",
        name = "save_script",
        annotations(
            title = "Save a script",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn save_script(&self, Parameters(args): Parameters<RuleArgs<ScriptRule>>) -> ToolResult {
        let mut rule = args.rule;
        rule.matcher = checked_matcher(rule.matcher)?;
        if rule.code.trim().is_empty() {
            return Err(
                "code is required: the JavaScript defining onRequest and/or onResponse".to_string(),
            );
        }
        if !(rule.run_on_request || rule.run_on_response || rule.answer_without_server) {
            return Err("Set runOnRequest, runOnResponse or answerWithoutServer: otherwise the script is never called".to_string());
        }
        let fallback_name = rule.matcher.url.clone();
        let mut edit = self.core.edit_rules().await;
        let (rule, created) = place(&mut edit.rules.scripts, rule, args.enabled, &fallback_name)?;
        self.commit(edit).await?;
        to_json(&json!({ "created": created, "rule": rule }))
    }

    #[tool(
        description = "Creates or replaces an exposed port: a local port that forwards every request to a remote host, so a client needs no proxy setting or certificate. TLS is used for remote port 443 or when forceSsl is set. `targets` adds more remote servers on the same port, chosen per request by the targetHeader (default X-Reroute-Target). With `anyDomain` the port serves any server and needs no remoteHost: the client names the server at the start of the path, as in http://<this Mac>:<localPort>/https://api.example.com/v1/users. `pairedOnly` limits the port to this Mac and to devices the user has paired with the QR code in the app; set it on an anyDomain port unless the user wants it open to the whole network. The answer includes the listener: its `error` says when the port could not be opened. Leave `id` out to create; with an `id` the rule is replaced as a whole.",
        name = "save_exposed_port",
        annotations(
            title = "Save an exposed port",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn save_exposed_port(
        &self,
        Parameters(args): Parameters<RuleArgs<ExposedPort>>,
    ) -> ToolResult {
        let mut rule = args.rule;
        rule.remote_host = rule.remote_host.trim().to_string();
        if rule.local_port == 0 {
            return Err("localPort is required: the port on this Mac to listen on".to_string());
        }
        if !rule.any_domain && (rule.remote_host.is_empty() || rule.remote_port == 0) {
            return Err("remoteHost and remotePort are required: where requests are forwarded to. Or set anyDomain, and each request names its server in the path".to_string());
        }
        if rule.local_port == self.core.engine.settings().await.port {
            return Err(format!(
                "Port {} is the proxy's own port; choose another localPort",
                rule.local_port
            ));
        }
        let fallback_name = if rule.any_domain {
            format!("Any domain on port {}", rule.local_port)
        } else {
            format!("{}:{}", rule.remote_host, rule.remote_port)
        };
        let mut edit = self.core.edit_rules().await;
        let (rule, created) = place(
            &mut edit.rules.exposed_ports,
            rule,
            args.enabled,
            &fallback_name,
        )?;
        let status = self.commit(edit).await?;
        let listener = status
            .engine
            .exposed_listeners
            .iter()
            .find(|listener| listener.rule_id == rule.id);
        to_json(&json!({ "created": created, "rule": rule, "listener": listener }))
    }

    #[tool(
        description = "Removes one rule for good. A mock's managed content is deleted with it.",
        annotations(
            title = "Delete a rule",
            read_only_hint = false,
            destructive_hint = true
        )
    )]
    async fn delete_rule(&self, Parameters(args): Parameters<DeleteRuleArgs>) -> ToolResult {
        let mut edit = self.core.edit_rules().await;
        let id = args.id.trim();
        match args.kind {
            RuleKind::Mock => remove(&mut edit.rules.mocks, id),
            RuleKind::Redirect => remove(&mut edit.rules.redirects, id),
            RuleKind::Expose => remove(&mut edit.rules.exposed_ports, id),
            RuleKind::Script => remove(&mut edit.rules.scripts, id),
        }?;
        self.commit(edit).await?;
        to_json(&json!({ "deleted": id }))
    }

    #[tool(
        description = "Switches one rule on or off without changing it, or, without an id, the whole kind: all mocks, all redirects, all exposed ports or all scripts.",
        annotations(
            title = "Enable or disable rules",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_rule_enabled(
        &self,
        Parameters(args): Parameters<SetRuleEnabledArgs>,
    ) -> ToolResult {
        let mut edit = self.core.edit_rules().await;
        let rules = &mut edit.rules;
        match args
            .id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            Some(id) => match args.kind {
                RuleKind::Mock => switch(&mut rules.mocks, id, args.enabled),
                RuleKind::Redirect => switch(&mut rules.redirects, id, args.enabled),
                RuleKind::Expose => switch(&mut rules.exposed_ports, id, args.enabled),
                RuleKind::Script => switch(&mut rules.scripts, id, args.enabled),
            }?,
            None => match args.kind {
                RuleKind::Mock => rules.mocks_enabled = args.enabled,
                RuleKind::Redirect => rules.redirects_enabled = args.enabled,
                RuleKind::Expose => rules.exposed_ports_enabled = args.enabled,
                RuleKind::Script => rules.scripts_enabled = args.enabled,
            },
        }
        self.commit(edit).await?;
        let scope: Value = match &args.id {
            Some(id) if !id.trim().is_empty() => json!({ "id": id.trim() }),
            _ => json!({ "allOfKind": true }),
        };
        to_json(&json!({ "enabled": args.enabled, "applied": scope }))
    }

    #[tool(
        description = "The script store: the keys scripts keep with reroute.store, sorted, each with its JSON value, when it was written (updated, ms since the epoch) and when it expires (expires, left out for a key that is kept). Expired keys are not listed. Pass a prefix to see one group of keys. context.sharedState lives under the shared. prefix.",
        annotations(title = "Get the script store", read_only_hint = true)
    )]
    async fn get_store(&self, Parameters(args): Parameters<GetStoreArgs>) -> ToolResult {
        let prefix = args.prefix.unwrap_or_default();
        let entries = self.core.kv_entries(&prefix);
        to_json(&json!({ "count": entries.len(), "entries": entries }))
    }

    #[tool(
        description = "Puts a JSON value in the script store under a key, replacing what was there; scripts read it with reroute.store.get(key) at their next call. With ttl the key expires after that many seconds. A key that is too long, a value over 256 KB or a store that is full (10000 keys, 16 MB) is refused with the reason.",
        name = "set_store_key",
        annotations(
            title = "Set a store key",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_store_key(&self, Parameters(args): Parameters<SetStoreKeyArgs>) -> ToolResult {
        let key = args.key;
        self.core
            .kv_set(&key, args.value, args.ttl.map(Duration::from_secs))?;
        let entry = self
            .core
            .kv_entries(&key)
            .into_iter()
            .find(|entry| entry.key == key);
        to_json(&json!({ "saved": true, "entry": entry }))
    }

    #[tool(
        description = "Removes one key from the script store. deleted is false when there was nothing under the key.",
        name = "delete_store_key",
        annotations(
            title = "Delete a store key",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true
        )
    )]
    async fn delete_store_key(
        &self,
        Parameters(args): Parameters<DeleteStoreKeyArgs>,
    ) -> ToolResult {
        let deleted = self.core.kv_delete(&args.key);
        to_json(&json!({ "key": args.key, "deleted": deleted }))
    }
}

#[tool_handler]
impl ServerHandler for RerouteTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new(SERVER_NAME, env!("CARGO_PKG_VERSION")).with_title("Reroute"),
            )
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(id: &str, name: &str, enabled: bool) -> RedirectRule {
        RedirectRule {
            id: id.into(),
            name: name.into(),
            enabled,
            to_host: "staging.test".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_rule_without_an_id_is_new_switched_on_and_goes_first() {
        let mut list = vec![remote("old", "Old", true)];
        let (rule, created) = place(&mut list, remote("", "", false), None, "api.test/*").unwrap();
        assert!(created && rule.enabled);
        assert_eq!(rule.id.len(), 12);
        assert_eq!(rule.name, "api.test/*");
        assert_eq!(
            list.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            [rule.id.as_str(), "old"]
        );

        let (off, _) = place(&mut list, remote("", "Off", true), Some(false), "x").unwrap();
        assert!(!off.enabled, "an explicit false is kept");
    }

    #[test]
    fn a_rule_with_an_id_replaces_it_in_place_and_keeps_what_was_left_out() {
        let mut list = vec![remote("a", "First", true), remote("b", "Second", false)];
        let mut change = remote("b", "", true);
        change.to_host = "other.test".into();
        let (rule, created) = place(&mut list, change, None, "fallback").unwrap();
        assert!(!created);
        assert!(!rule.enabled, "without `enabled` the rule stays off");
        assert_eq!(rule.name, "Second");
        assert_eq!(list[1].to_host, "other.test");
        assert_eq!(list.len(), 2);

        assert!(place(&mut list, remote("missing", "", true), None, "x").is_err());
    }

    #[test]
    fn remove_and_switch_report_an_unknown_id() {
        let mut list = vec![remote("a", "A", true)];
        switch(&mut list, "a", false).unwrap();
        assert!(!list[0].enabled);
        assert!(switch(&mut list, "nope", true).is_err());
        assert!(remove(&mut list, "nope").is_err());
        remove(&mut list, "a").unwrap();
        assert!(list.is_empty());
    }

    #[test]
    fn matchers_are_checked_and_their_method_tidied() {
        let ok = checked_matcher(Matcher {
            url: " api.test/* ".into(),
            method: "post".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(
            (ok.url.as_str(), ok.method.as_str()),
            ("api.test/*", "POST")
        );
        assert_eq!(
            checked_matcher(Matcher {
                url: "a.test".into(),
                ..Default::default()
            })
            .unwrap()
            .method,
            "ANY"
        );
        assert!(checked_matcher(Matcher::default()).is_err());
        let bad_regex = Matcher {
            url: "(".into(),
            mode: reroute_core::rules::matcher::MatchMode::Regex,
            ..Default::default()
        };
        assert!(checked_matcher(bad_regex).is_err());
    }

    #[test]
    fn the_extension_follows_the_content() {
        assert_eq!(extension_for("HTTP/1.1 404 Not Found\n\n{}"), "http");
        assert_eq!(extension_for("  {\"a\":1}"), "json");
        assert_eq!(extension_for("[1,2]"), "json");
        assert_eq!(extension_for("<!DOCTYPE html><html>"), "html");
        assert_eq!(extension_for("<HTML>"), "html");
        assert_eq!(extension_for("<note/>"), "xml");
        assert_eq!(extension_for("héllo wörld, just text"), "txt");
    }

    #[test]
    fn new_ids_are_distinct() {
        let ids: HashSet<String> = (0..200).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 200);
    }

    #[test]
    fn rule_arguments_take_enabled_separately_from_the_rule() {
        let args: RuleArgs<RedirectRule> =
            serde_json::from_value(json!({ "matcher": { "url": "a.test/*" }, "toHost": "b.test" }))
                .unwrap();
        assert_eq!(args.enabled, None);
        assert_eq!(args.rule.to_host, "b.test");
        let args: RuleArgs<RedirectRule> =
            serde_json::from_value(json!({ "enabled": false, "toHost": "b.test" })).unwrap();
        assert_eq!(args.enabled, Some(false));
    }
}
