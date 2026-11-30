//! The endpoint end to end: a real engine in a temporary folder, the server on a free
//! port, and JSON-RPC over HTTP the way an agent's client sends it.

use super::*;
use reroute_core::flow::{Flow, FlowSource, FlowState, FlowSummary};
use reroute_core::rules::MockTarget;
use reroute_core::trace::NewTraceLine;
use reroute_core::TraceLevel;
use reroute_core::{Engine, Settings};
use serde_json::{json, Value};
use std::sync::Mutex;

struct Harness {
    _dir: tempfile::TempDir,
    core: Core,
    server: McpServer,
    url: String,
    client: reqwest::Client,
    changes: Arc<Mutex<Vec<Change>>>,
}

async fn start() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(dir.path(), Settings::default(), Rules::default()).unwrap();
    let core = Core::new(engine, dir.path().to_path_buf());
    let changes = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&changes);
    let server = McpServer::new(
        core.clone(),
        Arc::new(move |change| seen.lock().unwrap().push(change)),
    );
    let status = server
        .apply(McpPrefs {
            enabled: true,
            port: 0,
        })
        .await;
    assert!(status.running, "{:?}", status.error);
    Harness {
        _dir: dir,
        core,
        server,
        url: status.url,
        client: reqwest::Client::builder().no_proxy().build().unwrap(),
        changes,
    }
}

impl Harness {
    fn post(&self, body: &Value) -> reqwest::RequestBuilder {
        self.client
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string())
    }

    /// Sends one JSON-RPC request and returns its `result`.
    async fn rpc(&self, method: &str, params: Value) -> Value {
        let response = self
            .post(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        assert!(status.is_success(), "{method}: {status} {text}");
        // A plain JSON answer, or the same message as the data line of an event stream.
        let message = text
            .lines()
            .find_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .filter(|data| !data.is_empty())
            .unwrap_or(&text);
        let message: Value =
            serde_json::from_str(message).unwrap_or_else(|err| panic!("{method}: {err}: {text}"));
        assert!(message.get("error").is_none(), "{method}: {message}");
        message["result"].clone()
    }

    /// Calls a tool; returns whether it reported an error and its answer.
    async fn call(&self, tool: &str, arguments: Value) -> (bool, Value) {
        let result = self
            .rpc(
                "tools/call",
                json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool}: {result}"));
        let failed = result["isError"].as_bool().unwrap_or(false);
        (
            failed,
            serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
        )
    }

    async fn ok(&self, tool: &str, arguments: Value) -> Value {
        let (failed, answer) = self.call(tool, arguments).await;
        assert!(!failed, "{tool}: {answer}");
        answer
    }

    async fn fails(&self, tool: &str, arguments: Value) -> String {
        let (failed, answer) = self.call(tool, arguments).await;
        assert!(failed, "{tool} should have failed: {answer}");
        answer.as_str().unwrap_or_default().to_string()
    }

    /// Stores a finished request the way the proxy would.
    fn capture(&self, method: &str, url: &str, status: u16) -> u64 {
        let host = url
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or_default()
            .to_string();
        let summary = FlowSummary {
            id: 0,
            method: method.into(),
            url: url.into(),
            scheme: "https".into(),
            host,
            path: "/".into(),
            client: "test".into(),
            client_addr: "127.0.0.1:1".into(),
            status: Some(status),
            state: FlowState::Completed,
            started_at: 1,
            duration_ms: Some(3),
            request_size: 0,
            response_size: Some(0),
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: Vec::new(),
            rule_ids: Vec::new(),
            is_websocket: false,
            error: None,
        };
        let flow = Flow {
            summary,
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            request_body: None,
            response_body: None,
            status_text: None,
            upstream_url: None,
            requested_url: None,
        };
        self.core.engine.store().insert(flow)
    }

    fn rule_changes(&self) -> usize {
        self.changes
            .lock()
            .unwrap()
            .iter()
            .filter(|change| matches!(change, Change::Rules { .. }))
            .count()
    }
}

#[tokio::test]
async fn a_client_can_initialize_and_see_every_tool() {
    let harness = start().await;
    let init = harness.rpc("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } })).await;
    assert_eq!(init["serverInfo"]["name"], "reroute");
    assert_eq!(init["serverInfo"]["title"], "Reroute");
    let instructions = init["instructions"].as_str().unwrap();
    assert!(instructions.contains("get_status"));
    // Agents are told the new address and tool names.
    let trace_via_proxy = format!(
        "http://{}{}",
        reroute_core::pipeline::INTERNAL_HOST,
        reroute_core::pipeline::TRACE_PATH
    );
    assert!(
        instructions.contains(&trace_via_proxy)
            && instructions.contains("traceUrl")
            && instructions.contains("get_trace"),
        "{instructions}"
    );

    let tools = harness.rpc("tools/list", json!({})).await;
    let mut names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "clear_flows",
            "delete_rule",
            "delete_store_key",
            "get_flow",
            "get_rules",
            "get_script_logs",
            "get_status",
            "get_store",
            "get_trace",
            "list_flows",
            "list_trace_lines",
            "save_exposed_port",
            "save_mock",
            "save_redirect",
            "save_script",
            "search_flows",
            "set_capturing",
            "set_rule_enabled",
            "set_store_key",
            "wait_for_flows",
        ]
    );
    // Every tool describes its arguments as an object, and says what it is for.
    for tool in tools["tools"].as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object", "{}", tool["name"]);
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| text.len() > 20),
            "{}",
            tool["name"]
        );
    }
    let exposed = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "save_exposed_port")
        .unwrap();
    assert!(exposed["description"]
        .as_str()
        .unwrap()
        .contains(reroute_core::rules::DEFAULT_TARGET_HEADER));
    // Rule arguments carry the engine's own fields, flattened beside `enabled`.
    let remote = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "save_redirect")
        .unwrap();
    for field in ["enabled", "matcher", "toHost", "toPort", "preserveHost"] {
        assert!(
            remote["inputSchema"]["properties"].get(field).is_some(),
            "{field} missing: {}",
            remote["inputSchema"]
        );
    }
}

#[tokio::test]
async fn captured_requests_can_be_listed_filtered_read_and_cleared() {
    let harness = start().await;
    let first = harness.capture("GET", "https://api.test/users", 200);
    let second = harness.capture("POST", "https://api.test/login", 401);
    harness.capture("GET", "https://cdn.test/app.js", 200);

    let status = harness.ok("get_status", json!({})).await;
    assert_eq!(status["flowCount"], 3);
    assert_eq!(status["lastFlowId"], 3);
    assert_eq!(status["capturing"], true);
    assert!(status["caCertPath"].as_str().unwrap().ends_with(".pem"));

    let all = harness.ok("list_flows", json!({})).await;
    assert_eq!(all["matched"], 3);
    assert_eq!(
        all["flows"][0]["url"], "https://cdn.test/app.js",
        "newest first"
    );

    let failed_logins = harness
        .ok("list_flows", json!({ "host": "api.test", "status": "4xx" }))
        .await;
    assert_eq!(failed_logins["matched"], 1);
    assert_eq!(failed_logins["flows"][0]["id"], second);

    let limited = harness.ok("list_flows", json!({ "limit": 1 })).await;
    assert_eq!(
        (limited["matched"].as_u64(), limited["returned"].as_u64()),
        (Some(3), Some(1))
    );

    let detail = harness.ok("get_flow", json!({ "id": first })).await;
    assert_eq!(detail["url"], "https://api.test/users");
    assert!(detail["requestHeaders"].is_array());
    assert!(harness
        .fails("get_flow", json!({ "id": 999 }))
        .await
        .contains("999"));
    assert!(harness
        .fails("list_flows", json!({ "status": "nope" }))
        .await
        .contains("nope"));

    let found = harness
        .ok("search_flows", json!({ "query": "LOGIN" }))
        .await;
    assert_eq!(found["flows"][0]["id"], second);

    let cleared = harness.ok("clear_flows", json!({ "ids": [first] })).await;
    assert_eq!(
        (cleared["removed"].as_u64(), cleared["captured"].as_u64()),
        (Some(1), Some(2))
    );
    harness.ok("clear_flows", json!({})).await;
    assert!(harness.core.engine.store().is_empty());
}

#[tokio::test]
async fn trace_lines_can_be_read_alone_and_among_the_flows_around_them() {
    let harness = start().await;
    let store = harness.core.engine.store();
    let log = |level: &str, tag: &str, message: &str, data: Option<Value>| {
        let line = NewTraceLine {
            level: TraceLevel::parse(level),
            tag: Some(tag.to_string()),
            message: message.to_string(),
            data,
        };
        store.insert_trace_line(line, "test".into(), "127.0.0.1:1".into())
    };

    let old = harness.capture("GET", "https://api.test/old", 200);
    let flag = log(
        "info",
        "flags",
        "new checkout is on",
        Some(json!({ "enabled": true })),
    );
    let request = harness.capture("POST", "https://api.test/v2/checkout", 201);
    let failure = log("error", "checkout", "payment declined", None);

    let status = harness.ok("get_status", json!({})).await;
    assert_eq!(
        (
            status["flowCount"].as_u64(),
            status["traceLineCount"].as_u64(),
            status["lastFlowId"].as_u64()
        ),
        (Some(2), Some(2), Some(failure))
    );
    assert_eq!(status["acceptTraceLines"], true);
    assert_eq!(
        status["traceUrl"],
        format!("http://127.0.0.1:{}/trace", status["port"])
    );
    assert_eq!(status["traceUrlViaProxy"], "http://reroute.gate/trace");

    let all = harness.ok("list_trace_lines", json!({})).await;
    assert_eq!(all["returned"], 2);
    assert_eq!(
        all["lines"][0],
        json!({ "id": flag, "time": all["lines"][0]["time"], "level": "info", "tag": "flags", "message": "new checkout is on", "data": { "enabled": true }, "client": "test" })
    );
    assert!(
        all["lines"][1].get("data").is_none(),
        "what is empty is left out"
    );

    let serious = harness
        .ok("list_trace_lines", json!({ "level": "warn" }))
        .await;
    assert_eq!(
        (
            serious["returned"].as_u64(),
            serious["lines"][0]["id"].as_u64()
        ),
        (Some(1), Some(failure))
    );
    let tagged = harness
        .ok(
            "list_trace_lines",
            json!({ "tag": "FLAGS", "contains": "ENABLED" }),
        )
        .await;
    assert_eq!(tagged["lines"][0]["id"], flag);
    assert_eq!(
        harness
            .ok("list_trace_lines", json!({ "afterId": failure }))
            .await["returned"],
        0
    );
    assert!(harness
        .fails("list_trace_lines", json!({ "level": "loud" }))
        .await
        .contains("loud"));

    // What happened after the old request, in order: the flag, the call it led to, the failure.
    let trace = harness.ok("get_trace", json!({ "afterId": old })).await;
    let entries: Vec<(&str, u64)> = trace["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["kind"].as_str().unwrap(), e["id"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        entries,
        [("line", flag), ("flow", request), ("line", failure)]
    );
    assert_eq!(trace["entries"][1]["url"], "https://api.test/v2/checkout");
    assert_eq!(trace["lastId"], failure);

    let newest = harness.ok("get_trace", json!({ "limit": 1 })).await;
    assert_eq!(
        (
            newest["skippedOlder"].as_u64(),
            newest["entries"][0]["id"].as_u64()
        ),
        (Some(3), Some(failure))
    );
    let nothing_new = harness.ok("get_trace", json!({ "afterId": failure })).await;
    assert_eq!(
        (
            nothing_new["returned"].as_u64(),
            nothing_new["lastId"].as_u64()
        ),
        (Some(0), Some(failure))
    );

    // Clearing takes trace lines along, by id or all at once.
    let cleared = harness
        .ok("clear_flows", json!({ "ids": [flag, request] }))
        .await;
    assert_eq!(
        cleared,
        json!({ "removed": 2, "captured": 1, "traceLines": 1 })
    );
    harness.ok("clear_flows", json!({})).await;
    assert_eq!(store.trace_line_count(), 0);
}

#[tokio::test]
async fn waiting_returns_requests_that_finish_later_and_times_out_otherwise() {
    let harness = start().await;
    let before = harness.capture("GET", "https://api.test/old", 200);

    let (waited, _) = tokio::join!(
        harness.ok(
            "wait_for_flows",
            json!({ "host": "api.test", "timeoutSeconds": 10 })
        ),
        async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            harness.capture("GET", "https://other.test/", 200);
            harness.capture("GET", "https://api.test/new", 201);
        }
    );
    assert_eq!(waited["timedOut"], false);
    assert_eq!(waited["returned"], 1);
    assert_eq!(
        waited["flows"][0]["url"], "https://api.test/new",
        "the request from before the call does not count"
    );

    // With afterId, what already arrived counts too.
    let caught_up = harness
        .ok(
            "wait_for_flows",
            json!({ "afterId": before, "count": 2, "timeoutSeconds": 5 }),
        )
        .await;
    assert_eq!(
        (
            caught_up["timedOut"].as_bool(),
            caught_up["returned"].as_u64()
        ),
        (Some(false), Some(2))
    );

    let nothing = harness
        .ok(
            "wait_for_flows",
            json!({ "host": "never.test", "timeoutSeconds": 1 }),
        )
        .await;
    assert_eq!(nothing["timedOut"], true);
    assert_eq!(nothing["returned"], 0);
}

#[tokio::test]
async fn pausing_capture_reaches_the_store_and_the_window() {
    let harness = start().await;
    harness
        .ok("set_capturing", json!({ "capturing": false }))
        .await;
    assert!(!harness.core.engine.store().capturing());
    assert!(matches!(
        harness.changes.lock().unwrap().last(),
        Some(Change::Capturing(false))
    ));
}

#[tokio::test]
async fn a_mock_is_saved_applied_and_cleaned_up() {
    let harness = start().await;
    let created = harness
        .ok(
            "save_mock",
            json!({ "matcher": { "url": "api.test/users*" }, "content": "{\"users\":[]}" }),
        )
        .await;
    assert_eq!(created["created"], true);
    let id = created["rule"]["id"].as_str().unwrap().to_string();
    assert_eq!(created["rule"]["enabled"], true);
    assert_eq!(created["rule"]["matcher"]["method"], "ANY");
    assert_eq!(created["rule"]["name"], "api.test/users*");

    // Applied to the engine, saved to disk, and the window was told.
    let applied = harness.core.engine.rules().await;
    assert_eq!(applied.mocks.len(), 1);
    let MockTarget::File {
        path,
        managed: true,
    } = &applied.mocks[0].target
    else {
        panic!("{:?}", applied.mocks[0].target)
    };
    assert!(path.ends_with(&format!("{id}.json")));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "{\"users\":[]}");
    assert_eq!(crate::files::load_rules(&harness.core.data_dir), applied);
    assert_eq!(harness.rule_changes(), 1);

    // Replacing it with an HTTP message moves the file to the matching extension.
    let replaced = harness.ok("save_mock", json!({ "id": id, "matcher": { "url": "api.test/users*", "method": "get" }, "content": "HTTP/1.1 503 Service Unavailable\n\nbusy", "delayMs": 200 })).await;
    assert_eq!(replaced["created"], false);
    assert_eq!(replaced["rule"]["matcher"]["method"], "GET");
    let files: Vec<_> = std::fs::read_dir(harness.core.mocks_dir())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, [format!("{id}.http")]);

    // Without a target the rule keeps the one it has.
    let renamed = harness
        .ok(
            "save_mock",
            json!({ "id": id, "name": "Users are down", "matcher": { "url": "api.test/users*" } }),
        )
        .await;
    assert_eq!(renamed["rule"]["target"]["managed"], true);
    assert_eq!(renamed["rule"]["name"], "Users are down");

    assert!(harness
        .fails("save_mock", json!({ "matcher": { "url": "a.test" } }))
        .await
        .contains("content"));
    assert!(harness
        .fails(
            "save_mock",
            json!({ "matcher": { "url": "" }, "content": "x" })
        )
        .await
        .contains("matcher.url"));
    assert!(harness
        .fails(
            "save_mock",
            json!({ "id": "missing", "matcher": { "url": "a.test" }, "content": "x" })
        )
        .await
        .contains("missing"));
    assert!(harness
        .fails(
            "save_mock",
            json!({ "matcher": { "url": "a.test" }, "filePath": "/no/such/file" })
        )
        .await
        .contains("/no/such/file"));

    harness
        .ok("delete_rule", json!({ "kind": "mock", "id": id }))
        .await;
    assert!(harness.core.engine.rules().await.mocks.is_empty());
    assert_eq!(
        std::fs::read_dir(harness.core.mocks_dir()).unwrap().count(),
        0,
        "the managed file goes with its rule"
    );
}

#[tokio::test]
async fn the_other_rule_kinds_are_created_switched_and_deleted() {
    let harness = start().await;

    let remote = harness.ok("save_redirect", json!({ "matcher": { "url": "https://api.test/*" }, "toHost": "staging.test", "toPort": 8443 })).await;
    assert_eq!(remote["rule"]["enabled"], true);
    let remote_id = remote["rule"]["id"].as_str().unwrap().to_string();
    assert!(harness
        .fails(
            "save_redirect",
            json!({ "matcher": { "url": "https://api.test/*" } })
        )
        .await
        .contains("toHost"));

    let script = harness.ok("save_script", json!({ "name": "Tag", "matcher": { "url": "api.test/*" }, "runOnRequest": true, "code": "async function onRequest(c, u, r) { return r; }" })).await;
    let script_id = script["rule"]["id"].as_str().unwrap().to_string();
    assert!(harness
        .fails(
            "save_script",
            json!({ "matcher": { "url": "api.test/*" }, "code": "x" })
        )
        .await
        .contains("runOnRequest"));

    // A newer rule goes first, so it wins over an older one for the same request.
    let newer = harness
        .ok(
            "save_redirect",
            json!({ "matcher": { "url": "https://api.test/v2/*" }, "toHost": "v2.test" }),
        )
        .await;
    let rules = harness.ok("get_rules", json!({})).await;
    assert_eq!(rules["redirects"][0]["id"], newer["rule"]["id"]);
    assert_eq!(rules["redirects"][1]["id"], remote_id.as_str());
    assert_eq!(rules["scripts"][0]["id"], script_id.as_str());
    let status = harness.ok("get_status", json!({})).await;
    assert_eq!(
        status["rules"],
        json!({ "mocks": { "enabled": true, "count": 0 }, "redirects": { "enabled": true, "count": 2 }, "exposedPorts": { "enabled": true, "count": 0 }, "scripts": { "enabled": true, "count": 1 } })
    );
    assert!(status["exposedListeners"].is_array());
    // Answering without the server is enough for a script to be called.
    let answering = harness.ok("save_script", json!({ "matcher": { "url": "mock.test/*" }, "answerWithoutServer": true, "code": "async function onResponse(c, u, q, r) { return r; }" })).await;
    assert_eq!(answering["rule"]["answerWithoutServer"], true);
    harness
        .ok(
            "delete_rule",
            json!({ "kind": "script", "id": answering["rule"]["id"] }),
        )
        .await;

    harness
        .ok(
            "set_rule_enabled",
            json!({ "kind": "redirect", "id": remote_id, "enabled": false }),
        )
        .await;
    harness
        .ok(
            "set_rule_enabled",
            json!({ "kind": "script", "enabled": false }),
        )
        .await;
    let rules = harness.core.engine.rules().await;
    assert!(!rules.redirects[1].enabled && rules.redirects[0].enabled);
    assert!(!rules.scripts_enabled && rules.scripts[0].enabled);
    assert!(
        harness
            .fails(
                "set_rule_enabled",
                json!({ "kind": "script", "id": remote_id, "enabled": true })
            )
            .await
            .contains(&remote_id),
        "an id of another kind is not found"
    );

    // Replacing without `enabled` keeps the rule switched off.
    let kept_off = harness.ok("save_redirect", json!({ "id": remote_id, "matcher": { "url": "https://api.test/*" }, "toHost": "other.test" })).await;
    assert_eq!(kept_off["rule"]["enabled"], false);
    assert_eq!(kept_off["rule"]["name"], "https://api.test/*");

    harness
        .ok("delete_rule", json!({ "kind": "script", "id": script_id }))
        .await;
    assert!(harness
        .fails("delete_rule", json!({ "kind": "script", "id": script_id }))
        .await
        .contains(&script_id));
    assert!(harness.core.engine.rules().await.scripts.is_empty());
    assert_eq!(
        crate::files::load_rules(&harness.core.data_dir),
        harness.core.engine.rules().await
    );
}

#[tokio::test]
async fn the_script_store_is_read_and_changed_by_an_agent() {
    let harness = start().await;
    let empty = harness.ok("get_store", json!({})).await;
    assert_eq!(empty, json!({ "count": 0, "entries": [] }));

    // A key with a time to live, and one that is kept.
    let token = harness
        .ok(
            "set_store_key",
            json!({ "key": "session:token", "value": "abc", "ttl": 3600 }),
        )
        .await;
    assert_eq!(token["saved"], true);
    assert_eq!(token["entry"]["key"], "session:token");
    assert_eq!(token["entry"]["value"], "abc");
    let updated = token["entry"]["updated"].as_u64().unwrap();
    let expires = token["entry"]["expires"].as_u64().unwrap();
    assert!(
        (3_599_000..=3_601_000).contains(&(expires - updated)),
        "{token}"
    );
    let hits = harness
        .ok(
            "set_store_key",
            json!({ "key": "hits", "value": { "count": 3, "tags": ["a"] } }),
        )
        .await;
    assert!(hits["entry"].get("expires").is_none(), "{hits}");

    // Listed sorted, with the engine's store behind it; a prefix narrows the list.
    let all = harness.ok("get_store", json!({})).await;
    assert_eq!(all["count"], 2);
    assert_eq!(all["entries"][0]["key"], "hits");
    assert_eq!(
        all["entries"][0]["value"],
        json!({ "count": 3, "tags": ["a"] })
    );
    assert_eq!(all["entries"][1]["key"], "session:token");
    let some = harness
        .ok("get_store", json!({ "prefix": "session:" }))
        .await;
    assert_eq!(some["count"], 1);
    assert_eq!(some["entries"][0]["key"], "session:token");
    assert_eq!(
        harness.core.engine.kv().get("session:token"),
        Some(json!("abc"))
    );

    // A refused value answers the store's own message.
    assert!(harness
        .fails("set_store_key", json!({ "key": "", "value": 1 }))
        .await
        .contains("cannot be empty"));
    let big = "x".repeat(300 * 1024);
    assert!(harness
        .fails("set_store_key", json!({ "key": "big", "value": big }))
        .await
        .contains("256 KB"));
    assert_eq!(harness.ok("get_store", json!({})).await["count"], 2);

    // Replacing keeps one key; deleting says whether there was one.
    harness
        .ok("set_store_key", json!({ "key": "hits", "value": 4 }))
        .await;
    assert_eq!(harness.core.engine.kv().get("hits"), Some(json!(4)));
    let gone = harness
        .ok("delete_store_key", json!({ "key": "hits" }))
        .await;
    assert_eq!(gone, json!({ "key": "hits", "deleted": true }));
    let again = harness
        .ok("delete_store_key", json!({ "key": "hits" }))
        .await;
    assert_eq!(again["deleted"], false);
    assert_eq!(harness.core.kv_entries("").len(), 1);
}

#[tokio::test]
async fn an_exposed_port_reports_its_listener() {
    let harness = start().await;
    // Take a port so the rule's listener cannot open it.
    let taken = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = taken.local_addr().unwrap().port();

    let saved = harness
        .ok(
            "save_exposed_port",
            json!({ "localPort": port, "remoteHost": "localhost", "remotePort": 9 }),
        )
        .await;
    assert_eq!(saved["rule"]["name"], "localhost:9");
    assert_eq!(saved["listener"]["localPort"], port);
    assert!(saved["listener"]["error"].is_string(), "{saved}");

    assert!(harness
        .fails(
            "save_exposed_port",
            json!({ "localPort": 9090, "remoteHost": "localhost", "remotePort": 9 })
        )
        .await
        .contains("proxy's own port"));
    assert!(harness
        .fails("save_exposed_port", json!({ "localPort": 4001 }))
        .await
        .contains("remoteHost"));
}

#[tokio::test]
async fn an_any_domain_exposed_port_needs_no_remote_host() {
    let harness = start().await;
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);

    let saved = harness
        .ok(
            "save_exposed_port",
            json!({ "localPort": port, "anyDomain": true, "pairedOnly": true }),
        )
        .await;
    assert_eq!(saved["rule"]["name"], format!("Any domain on port {port}"));
    assert_eq!(
        (&saved["rule"]["anyDomain"], &saved["rule"]["pairedOnly"]),
        (&json!(true), &json!(true))
    );
    assert!(
        saved["listener"]["error"].is_null() && saved["listener"]["warning"].is_null(),
        "{saved}"
    );
    // The pairing token is the user's to hand out: no tool shows it.
    let status = harness.ok("get_status", json!({})).await.to_string();
    let token = harness.core.engine.devices().snapshot().token;
    assert!(!status.contains(&token) && !saved.to_string().contains(&token));
}

/// A server that answers every request with the same body, and its address.
async fn origin(body: &'static str) -> SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request).await;
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    addr
}

#[tokio::test]
async fn a_rule_saved_by_an_agent_changes_what_the_proxy_answers() {
    // The proxy on a free port, with the endpoint beside it as in the app.
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(
        dir.path(),
        Settings {
            port: free,
            allow_lan: false,
            ..Settings::default()
        },
        Rules::default(),
    )
    .unwrap();
    let started = engine.start().await;
    assert!(started.running, "{:?}", started.error);
    let core = Core::new(engine, dir.path().to_path_buf());
    let server = McpServer::new(core.clone(), Arc::new(|_| {}));
    let status = server
        .apply(McpPrefs {
            enabled: true,
            port: 0,
        })
        .await;
    let harness = Harness {
        _dir: dir,
        core,
        server,
        url: status.url,
        client: reqwest::Client::builder().no_proxy().build().unwrap(),
        changes: Arc::default(),
    };

    let origin = origin("from the server").await;
    let through_proxy = reqwest::Client::builder()
        .proxy(reqwest::Proxy::http(format!("http://127.0.0.1:{free}")).unwrap())
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{}/users", origin.port());
    let fetch = || async {
        through_proxy
            .get(&url)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    };

    // What the agent sees of a request it sent through the proxy.
    let proxy_url = harness.ok("get_status", json!({})).await["proxyUrl"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(proxy_url, format!("http://127.0.0.1:{free}"));
    assert_eq!(fetch().await, "from the server");
    let seen = harness
        .ok(
            "wait_for_flows",
            json!({ "afterId": 0, "urlContains": "/users", "timeoutSeconds": 5 }),
        )
        .await;
    assert_eq!(seen["timedOut"], false, "{seen}");
    let id = seen["flows"][0]["id"].as_u64().unwrap();
    let detail = harness.ok("get_flow", json!({ "id": id })).await;
    assert_eq!(detail["status"], 200);
    assert_eq!(detail["responseBody"]["text"], "from the server");

    // The agent mocks the answer; the next request gets it and is marked as mocked.
    let rule = harness.ok("save_mock", json!({ "matcher": { "url": format!("127.0.0.1:{}/users", origin.port()) }, "content": "HTTP/1.1 418 I'm a teapot\ncontent-type: application/json\n\n{\"mocked\":true}" })).await;
    let response = through_proxy.get(&url).send().await.unwrap();
    assert_eq!(response.status(), 418);
    assert_eq!(response.text().await.unwrap(), "{\"mocked\":true}");
    let mocked = harness.ok("list_flows", json!({ "tag": "mock" })).await;
    assert_eq!(mocked["matched"], 1, "{mocked}");
    assert_eq!(mocked["flows"][0]["status"], 418);

    // Switched off, the server answers again.
    harness
        .ok(
            "set_rule_enabled",
            json!({ "kind": "mock", "id": rule["rule"]["id"], "enabled": false }),
        )
        .await;
    assert_eq!(fetch().await, "from the server");
}

#[tokio::test]
async fn only_local_non_browser_requests_to_the_endpoint_are_served() {
    let harness = start().await;
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
    assert!(harness
        .post(&list)
        .send()
        .await
        .unwrap()
        .status()
        .is_success());

    // A page on another site that resolved its own name to 127.0.0.1 (DNS rebinding).
    let rebound = harness
        .post(&list)
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(rebound.status(), 403);
    // Any page in a browser, even a local one.
    for origin in ["https://evil.example", "http://localhost:3000", "null"] {
        let from_page = harness
            .post(&list)
            .header("origin", origin)
            .send()
            .await
            .unwrap();
        assert_eq!(from_page.status(), 403, "{origin}");
    }
    let elsewhere = harness
        .client
        .get(harness.url.replace("/mcp", "/"))
        .send()
        .await
        .unwrap();
    assert_eq!(elsewhere.status(), 404);
}

#[tokio::test]
async fn the_endpoint_follows_its_preferences() {
    let harness = start().await;
    let port: u16 = harness
        .url
        .trim_end_matches("/mcp")
        .rsplit(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();

    let off = harness
        .server
        .apply(McpPrefs {
            enabled: false,
            port,
        })
        .await;
    assert!(!off.running && !off.enabled && off.error.is_none());
    assert!(
        harness.client.get(&harness.url).send().await.is_err(),
        "the port is closed"
    );

    // Back on, on the port that was just released.
    let on = harness
        .server
        .apply(McpPrefs {
            enabled: true,
            port,
        })
        .await;
    assert!(on.running, "{:?}", on.error);
    assert_eq!(on.url, format!("http://127.0.0.1:{port}/mcp"));
    harness.ok("get_status", json!({})).await;

    // A port held by another program is reported, not fatal.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = harness
        .server
        .apply(McpPrefs {
            enabled: true,
            port: taken.local_addr().unwrap().port(),
        })
        .await;
    assert!(!busy.running && busy.enabled);
    assert!(
        busy.error
            .as_deref()
            .is_some_and(|error| error.contains("already in use")),
        "{:?}",
        busy.error
    );

    let own = harness
        .server
        .apply(McpPrefs {
            enabled: true,
            port: Settings::default().port,
        })
        .await;
    assert!(
        own.error
            .as_deref()
            .is_some_and(|error| error.contains("proxy's own port")),
        "{:?}",
        own.error
    );

    // The status keeps reporting the last answer.
    assert_eq!(harness.server.status().await.error, own.error);
}

#[test]
fn preferences_default_to_off_and_reject_port_zero() {
    assert_eq!(
        McpPrefs::default(),
        McpPrefs {
            enabled: false,
            port: DEFAULT_PORT
        }
    );
    assert!(McpPrefs {
        enabled: true,
        port: 0
    }
    .validated()
    .is_err());
    // A file from a version that only stored the switch keeps the default port.
    let prefs: McpPrefs = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
    assert_eq!(
        prefs,
        McpPrefs {
            enabled: true,
            port: DEFAULT_PORT
        }
    );
}
