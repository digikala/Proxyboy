//! Runs scripts: user JavaScript that inspects or changes a request or response.
//!
//! A script is plain JavaScript defining `onRequest(context, url, request)` and/or
//! `onResponse(context, url, request, response)`. Each call gets a fresh QuickJS
//! runtime: no state leaks between requests except `context.sharedState`, and a
//! runaway script is stopped by a time and memory limit. Scripts have no file,
//! network or timer access.

use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use rquickjs::{CatchResultExt, Context, Function, Promise, Runtime};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long one `onRequest` / `onResponse` call may run.
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// Bodies larger than this are passed through without running the script.
pub const BODY_LIMIT: usize = 20 * 1024 * 1024;
const MEMORY_LIMIT: usize = 128 * 1024 * 1024;
const MAX_LOG_ENTRIES: usize = 2_000;
/// Longer console messages are cut: logging a whole response body should not freeze the console.
const MAX_LOG_MESSAGE_CHARS: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Request,
    Response,
}

impl Phase {
    fn function(self) -> &'static str {
        match self {
            Phase::Request => "onRequest",
            Phase::Response => "onResponse",
        }
    }
}

/// What a successful call produced.
#[derive(Debug)]
pub struct Outcome {
    /// The request or response object the function returned (or mutated in place).
    pub value: Value,
    /// Whether `body` differs from what was passed in.
    pub body_changed: bool,
    pub shared_state: Value,
}

/// Result of one call, with whatever the script logged, also when it failed.
#[derive(Debug)]
pub struct RunOutput {
    pub result: Result<Outcome, String>,
    /// `(level, message)` pairs from `console.log` and friends, in order.
    pub logs: Vec<(String, String)>,
}

/// Installed before the user's code: a `console` that records instead of printing.
const PRELUDE: &str = r#"
globalThis.__logs = [];
(() => {
  const format = (value) => {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return value.stack ? `${value.name}: ${value.message}\n${value.stack}` : String(value);
    if (value === undefined) return 'undefined';
    if (typeof value === 'function') return value.toString();
    try {
      const text = JSON.stringify(value, null, 2);
      return text === undefined ? String(value) : text;
    } catch {
      return String(value);
    }
  };
  const record = (level) => (...args) => {
    if (__logs.length < 500) __logs.push([level, args.map(format).join(' ')]);
  };
  globalThis.console = { log: record('log'), debug: record('log'), info: record('info'), warn: record('warn'), error: record('error') };
})();
"#;

/// Installed after the user's code: calls the right function and packs up the result.
const RUNNER: &str = r#"
globalThis.__run = async (inputJson) => {
  const input = JSON.parse(inputJson);
  const lower = (key) => (typeof key === 'string' ? key.toLowerCase() : key);
  // Header names are case-insensitive; let scripts read and write them in any case.
  const caseless = (headers) => new Proxy(headers, {
    get: (target, key) => target[lower(key)],
    set: (target, key, value) => { target[lower(key)] = value; return true; },
    has: (target, key) => lower(key) in target,
    deleteProperty: (target, key) => delete target[lower(key)],
  });
  const subject = input.phase === 'request' ? input.request : input.response;
  const name = input.phase === 'request' ? 'onRequest' : 'onResponse';
  const bodyBefore = JSON.stringify(subject.body);
  input.request.headers = caseless(input.request.headers);
  if (input.response) input.response.headers = caseless(input.response.headers);
  try {
    const handler = globalThis[name];
    if (typeof handler !== 'function') throw new Error(`The script does not define ${name}()`);
    let result = input.phase === 'request'
      ? await handler(input.context, input.url, input.request)
      : await handler(input.context, input.url, input.request, input.response);
    // A handler that edits its argument and forgets to return it still counts.
    if (result === undefined || result === null) result = subject;
    if (typeof result !== 'object') throw new Error(`${name}() must return the ${input.phase} object`);
    // A replaced headers object may use any case; later keys win, like the proxy above.
    const headers = {};
    for (const [key, value] of Object.entries(result.headers ?? {})) headers[key.toLowerCase()] = value;
    result.headers = headers;
    const bodyAfter = JSON.stringify(result.body);
    return JSON.stringify({ ok: true, value: result, bodyChanged: bodyAfter !== bodyBefore, sharedState: input.context.sharedState ?? {}, logs: __logs });
  } catch (error) {
    const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
    return JSON.stringify({ ok: false, error: message, logs: __logs });
  }
};
"#;

/// Runs `code` for one phase. Blocks for up to `timeout`; call it from a blocking task.
///
/// `input` is `{ phase, context, url, request, response }`.
pub fn run(code: &str, phase: Phase, input: &Value, timeout: Duration) -> RunOutput {
    let failed = |message: String| RunOutput {
        result: Err(message),
        logs: Vec::new(),
    };

    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(err) => return failed(format!("Could not start the script engine: {err}")),
    };
    runtime.set_memory_limit(MEMORY_LIMIT);
    let deadline = Instant::now() + timeout;
    let timed_out = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&timed_out);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let expired = Instant::now() >= deadline;
        if expired {
            flag.store(true, Ordering::Relaxed);
        }
        expired
    })));
    let context = match Context::full(&runtime) {
        Ok(context) => context,
        Err(err) => return failed(format!("Could not start the script engine: {err}")),
    };

    let input_json = input.to_string();
    let raw: Result<String, String> = context.with(|ctx| {
        ctx.eval::<rquickjs::Value, _>(PRELUDE).catch(&ctx).map_err(|e| e.to_string())?;
        // The user's code is evaluated on its own so line numbers in errors are theirs.
        ctx.eval::<rquickjs::Value, _>(code).catch(&ctx).map_err(|e| describe_load_error(&e.to_string()))?;
        ctx.eval::<rquickjs::Value, _>(RUNNER).catch(&ctx).map_err(|e| e.to_string())?;
        let runner: Function = ctx.globals().get("__run").catch(&ctx).map_err(|e| e.to_string())?;
        let promise: Promise = runner.call((input_json,)).catch(&ctx).map_err(|e| e.to_string())?;
        match promise.finish::<String>() {
            Ok(text) => Ok(text),
            // The job queue ran dry with the promise still pending: something awaited never settles.
            Err(rquickjs::Error::WouldBlock) => Err(format!(
                "{}() never finished: it awaits something that does not resolve (scripts have no timers or network access)",
                phase.function()
            )),
            Err(err) => Err(Err::<(), _>(err).catch(&ctx).map_err(|e| e.to_string()).unwrap_err()),
        }
    });

    let text = match raw {
        Ok(text) => text,
        Err(_) if timed_out.load(Ordering::Relaxed) => {
            return failed(format!(
                "The script ran longer than {} seconds and was stopped",
                timeout.as_secs_f32()
            ));
        }
        Err(message) => return failed(message.trim().to_string()),
    };

    let Ok(mut parsed) = serde_json::from_str::<Value>(&text) else {
        return failed("The script returned something that is not valid JSON".to_string());
    };
    let logs = parsed["logs"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let result = if parsed["ok"] == true {
        Ok(Outcome {
            value: parsed["value"].take(),
            body_changed: parsed["bodyChanged"] == true,
            shared_state: parsed["sharedState"].take(),
        })
    } else {
        Err(parsed["error"]
            .as_str()
            .unwrap_or("The script failed")
            .to_string())
    };
    RunOutput { result, logs }
}

/// Turns the engine's report of a script that does not load, e.g.
/// "Error: invalid property name\n    at eval_script:1:22", into
/// "invalid property name (line 1, column 22)".
fn describe_load_error(report: &str) -> String {
    let mut lines = report.lines();
    let message = lines
        .next()
        .unwrap_or("")
        .trim_start_matches("Error:")
        .trim();
    // The frame is written "at eval_script:1:22" or "at <eval> (eval_script:2:1)".
    let position = lines.find_map(|line| {
        let at = &line[line.find("eval_script:")? + "eval_script:".len()..];
        let (row, rest) = at.split_once(':')?;
        let column: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!row.is_empty() && row.chars().all(|c| c.is_ascii_digit()) && !column.is_empty())
            .then(|| (row.to_string(), column))
    });
    match position {
        Some((line, column)) => format!("{message} (line {line}, column {column})"),
        None => message.to_string(),
    }
}

// ---------------------------------------------------------------- bodies

/// How a body was handed to the script, which decides how its edited form is written back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Parsed JSON: the script sees an object or array.
    Json,
    /// `application/x-www-form-urlencoded`: the script sees an object of fields.
    Form,
    /// Any other text: the script sees a string.
    Text,
    /// Not text: the script sees `null` and can only replace the body.
    Binary,
}

fn is_json_type(content_type: &str) -> bool {
    content_type.contains("json")
}

/// Converts a decoded (not content-encoded) body into what the script sees.
pub fn body_to_value(body: &[u8], content_type: Option<&str>) -> (Value, BodyKind) {
    let content_type = content_type.unwrap_or("").to_ascii_lowercase();
    let Ok(text) = std::str::from_utf8(body) else {
        return (Value::Null, BodyKind::Binary);
    };
    if is_json_type(&content_type) {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            return (value, BodyKind::Json);
        }
    }
    if content_type.contains("x-www-form-urlencoded") {
        return (pairs_to_value(form_urlencoded::parse(body)), BodyKind::Form);
    }
    (Value::String(text.to_string()), BodyKind::Text)
}

/// Converts what the script left in `body` back into bytes.
pub fn value_to_body(value: &Value, kind: BodyKind) -> Vec<u8> {
    match value {
        Value::Null => Vec::new(),
        Value::String(text) => text.clone().into_bytes(),
        // A form stays a form when the script only edited its fields.
        Value::Object(fields) if kind == BodyKind::Form => value_to_pairs(fields).into_bytes(),
        other => serde_json::to_vec(other).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------- headers and queries

/// Headers as an object. A name that occurs several times becomes an array of values.
pub fn headers_to_value(headers: &HeaderMap) -> Value {
    let mut out = Map::new();
    for (name, value) in headers {
        let value = Value::String(String::from_utf8_lossy(value.as_bytes()).into_owned());
        match out.get_mut(name.as_str()) {
            None => {
                out.insert(name.as_str().to_string(), value);
            }
            Some(Value::Array(values)) => values.push(value),
            Some(existing) => *existing = Value::Array(vec![existing.take(), value]),
        }
    }
    Value::Object(out)
}

/// Rebuilds headers from the script's object. Errors name the offending header.
pub fn value_to_headers(value: &Value) -> Result<HeaderMap, String> {
    let Some(fields) = value.as_object() else {
        return Err("headers must be an object".to_string());
    };
    let mut headers = HeaderMap::new();
    for (name, value) in fields {
        let header = HeaderName::try_from(name.as_str())
            .map_err(|_| format!("\"{name}\" is not a valid header name"))?;
        let values: Vec<&Value> = match value {
            Value::Array(values) => values.iter().collect(),
            single => vec![single],
        };
        for value in values {
            let text = match value {
                Value::String(text) => text.clone(),
                // `headers["x"] = undefined` disappears in JSON; null means "remove".
                Value::Null => continue,
                other => other.to_string(),
            };
            let value = HeaderValue::try_from(text.as_str()).map_err(|_| {
                format!("The value of header \"{name}\" contains characters that are not allowed")
            })?;
            headers.append(header.clone(), value);
        }
    }
    Ok(headers)
}

/// A query string as an object. A key that occurs several times becomes an array.
pub fn query_to_value(query: Option<&str>) -> Value {
    pairs_to_value(form_urlencoded::parse(query.unwrap_or("").as_bytes()))
}

/// The inverse of [`query_to_value`]; `None` when there is nothing left.
pub fn value_to_query(value: &Value) -> Option<String> {
    let query = value_to_pairs(value.as_object()?);
    (!query.is_empty()).then_some(query)
}

fn pairs_to_value<'a>(
    pairs: impl Iterator<Item = (std::borrow::Cow<'a, str>, std::borrow::Cow<'a, str>)>,
) -> Value {
    let mut out = Map::new();
    for (key, value) in pairs {
        let value = Value::String(value.into_owned());
        match out.get_mut(key.as_ref()) {
            None => {
                out.insert(key.into_owned(), value);
            }
            Some(Value::Array(values)) => values.push(value),
            Some(existing) => *existing = Value::Array(vec![existing.take(), value]),
        }
    }
    Value::Object(out)
}

fn value_to_pairs(fields: &Map<String, Value>) -> String {
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    for (key, value) in fields {
        let values: Vec<&Value> = match value {
            Value::Array(values) => values.iter().collect(),
            single => vec![single],
        };
        for value in values {
            match value {
                Value::Null => continue,
                Value::String(text) => serializer.append_pair(key, text),
                other => serializer.append_pair(key, &other.to_string()),
            };
        }
    }
    serializer.finish()
}

/// Expands a leading `~/` so scripts can write `response.bodyFilePath = "~/mock.json"`.
///
/// The home folder is asked of the system, not read from `HOME`: Windows does not set
/// that variable and names the folder in `USERPROFILE` instead.
pub fn expand_home(path: &str) -> std::path::PathBuf {
    expand_home_in(path, std::env::home_dir().as_deref())
}

/// `path` with a leading `~` replaced by `home`. On Windows `~\` counts too, since paths
/// are written with either slash there. Anything else, such as `~name/`, is left alone.
fn expand_home_in(path: &str, home: Option<&std::path::Path>) -> std::path::PathBuf {
    let rest = if path == "~" {
        Some("")
    } else {
        path.strip_prefix("~/").or_else(|| {
            if cfg!(windows) {
                path.strip_prefix("~\\")
            } else {
                None
            }
        })
    };
    match (rest, home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => std::path::PathBuf::from(path),
    }
}

// ---------------------------------------------------------------- console

/// One line in the script console.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptLogEntry {
    /// Increases by one per entry; the UI asks for "everything after N".
    pub seq: u64,
    /// Epoch milliseconds.
    pub time: u64,
    /// "log", "info", "warn" or "error".
    pub level: String,
    pub rule_id: String,
    pub rule_name: String,
    pub phase: Phase,
    pub url: String,
    pub message: String,
}

/// The most recent output of all scripts.
#[derive(Default)]
pub struct ScriptConsole {
    inner: Mutex<(VecDeque<ScriptLogEntry>, u64)>,
}

impl ScriptConsole {
    pub fn push(
        &self,
        rule_id: &str,
        rule_name: &str,
        phase: Phase,
        url: &str,
        level: &str,
        mut message: String,
    ) {
        if let Some((cut, _)) = message.char_indices().nth(MAX_LOG_MESSAGE_CHARS) {
            let dropped = message[cut..].chars().count();
            message.truncate(cut);
            message.push_str(&format!("\n… ({dropped} more characters not shown)"));
        }
        let mut inner = self.inner.lock().unwrap();
        inner.1 += 1;
        let entry = ScriptLogEntry {
            seq: inner.1,
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            level: level.to_string(),
            rule_id: rule_id.to_string(),
            rule_name: rule_name.to_string(),
            phase,
            url: url.to_string(),
            message,
        };
        inner.0.push_back(entry);
        while inner.0.len() > MAX_LOG_ENTRIES {
            inner.0.pop_front();
        }
    }

    /// Entries with a sequence number above `after`, oldest first.
    pub fn since(&self, after: u64) -> Vec<ScriptLogEntry> {
        self.inner
            .lock()
            .unwrap()
            .0
            .iter()
            .filter(|entry| entry.seq > after)
            .cloned()
            .collect()
    }

    pub fn clear(&self) {
        self.inner.lock().unwrap().0.clear();
    }
}

/// The input object handed to the runner.
pub fn input(
    phase: Phase,
    context: Value,
    url: &str,
    request: Value,
    response: Option<Value>,
) -> Value {
    json!({ "phase": phase, "context": context, "url": url, "request": request, "response": response })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_tilde_is_the_home_folder() {
        let home = std::path::Path::new("/Users/me");
        assert_eq!(
            expand_home_in("~/mocks/a.json", Some(home)),
            home.join("mocks/a.json")
        );
        assert_eq!(expand_home_in("~", Some(home)), home.join(""));
        // Not the home folder: another user's, a tilde further in, a plain path.
        for path in ["~other/a.json", "/tmp/~/a.json", "a.json", ""] {
            assert_eq!(
                expand_home_in(path, Some(home)),
                std::path::PathBuf::from(path)
            );
        }
        // Without a home folder the path is used as written.
        assert_eq!(
            expand_home_in("~/a.json", None),
            std::path::PathBuf::from("~/a.json")
        );
    }

    /// Windows writes paths with either slash.
    #[cfg(windows)]
    #[test]
    fn a_tilde_and_a_backslash_is_the_home_folder_on_windows() {
        let home = std::path::Path::new(r"C:\Users\me");
        assert_eq!(
            expand_home_in(r"~\mocks\a.json", Some(home)),
            home.join(r"mocks\a.json")
        );
        assert_eq!(
            expand_home_in("~/mocks/a.json", Some(home)),
            home.join("mocks/a.json")
        );
    }

    /// The system knows the home folder even where `HOME` is not set, as on Windows.
    #[test]
    fn the_home_folder_comes_from_the_system() {
        let home = std::env::home_dir().expect("the test machine has a home folder");
        assert_eq!(expand_home("~/a.json"), home.join("a.json"));
    }

    fn request() -> Value {
        json!({
            "method": "GET", "scheme": "https", "host": "api.example.com", "port": 443, "path": "/v1/users",
            "queries": { "page": "2" },
            "headers": { "accept": "application/json", "x-trace": "abc" },
            "body": { "name": "old" }
        })
    }

    fn run_request(code: &str) -> RunOutput {
        let input = input(
            Phase::Request,
            json!({ "sharedState": {} }),
            "https://api.example.com/v1/users?page=2",
            request(),
            None,
        );
        run(code, Phase::Request, &input, Duration::from_secs(2))
    }

    #[test]
    fn handler_can_edit_headers_queries_and_body() {
        let out = run_request(
            r#"async function onRequest(context, url, request) {
                 request.headers["X-New"] = "1";
                 request.queries.page = "3";
                 request.body.name = "new";
                 return request;
               }"#,
        );
        let outcome = out.result.expect("script succeeds");
        assert_eq!(outcome.value["headers"]["x-new"], "1");
        assert_eq!(outcome.value["headers"]["accept"], "application/json");
        assert_eq!(outcome.value["queries"]["page"], "3");
        assert_eq!(outcome.value["body"]["name"], "new");
        assert!(outcome.body_changed);
    }

    #[test]
    fn header_names_are_case_insensitive_for_the_script() {
        let out = run_request(
            r#"function onRequest(context, url, request) {
                 console.log(request.headers["Accept"], "X-Trace" in request.headers);
                 request.headers["ACCEPT"] = "text/plain";
                 delete request.headers["X-TRACE"];
                 return request;
               }"#,
        );
        assert_eq!(
            out.logs,
            vec![("log".to_string(), "application/json true".to_string())]
        );
        let outcome = out.result.unwrap();
        assert_eq!(outcome.value["headers"], json!({ "accept": "text/plain" }));
        assert!(!outcome.body_changed, "the body was not touched");
    }

    #[test]
    fn a_handler_that_forgets_to_return_still_applies_its_edits() {
        let out = run_request(
            r#"function onRequest(context, url, request) { request.method = "POST"; }"#,
        );
        assert_eq!(out.result.unwrap().value["method"], "POST");
    }

    #[test]
    fn console_output_is_captured_with_levels_and_pretty_objects() {
        let out = run_request(
            r#"function onRequest(context, url, request) {
                 console.log("url is", url);
                 console.warn({ a: 1 });
                 console.error(new Error("careful"));
                 return request;
               }"#,
        );
        assert_eq!(
            out.logs[0],
            (
                "log".to_string(),
                "url is https://api.example.com/v1/users?page=2".to_string()
            )
        );
        assert_eq!(
            out.logs[1],
            ("warn".to_string(), "{\n  \"a\": 1\n}".to_string())
        );
        assert_eq!(out.logs[2].0, "error");
        assert!(out.logs[2].1.starts_with("Error: careful"));
    }

    #[test]
    fn thrown_errors_are_reported_and_logs_before_them_are_kept() {
        let out = run_request(
            r#"function onRequest() { console.log("before"); throw new TypeError("nope"); }"#,
        );
        assert_eq!(out.result.unwrap_err(), "TypeError: nope");
        assert_eq!(out.logs, vec![("log".to_string(), "before".to_string())]);
    }

    #[test]
    fn syntax_errors_are_reported() {
        let message = run_request("function onRequest( {").result.unwrap_err();
        assert_eq!(message, "invalid property name (line 1, column 22)");
        // An error thrown while the script loads points at its line too.
        let message = run_request("const a = 1;\nundefinedFunction();")
            .result
            .unwrap_err();
        assert!(
            message.contains("undefinedFunction") && message.contains("(line 2, column"),
            "{message}"
        );
    }

    #[test]
    fn a_missing_handler_is_named() {
        assert_eq!(
            run_request("const x = 1;").result.unwrap_err(),
            "Error: The script does not define onRequest()"
        );
    }

    #[test]
    fn an_endless_loop_is_stopped_by_the_time_limit() {
        let input = input(
            Phase::Request,
            json!({}),
            "https://a.example/",
            request(),
            None,
        );
        let started = Instant::now();
        let out = run(
            "function onRequest() { while (true) {} }",
            Phase::Request,
            &input,
            Duration::from_millis(200),
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(
            out.result.unwrap_err(),
            "The script ran longer than 0.2 seconds and was stopped"
        );
    }

    #[test]
    fn a_promise_that_never_settles_is_an_error_not_a_hang() {
        let out = run_request("async function onRequest() { await new Promise(() => {}); }");
        assert!(out
            .result
            .unwrap_err()
            .starts_with("onRequest() never finished"));
    }

    #[test]
    fn response_handler_sees_both_objects_and_shared_state_comes_back() {
        let response = json!({ "statusCode": 200, "headers": { "content-type": "application/json" }, "body": { "items": [1, 2] } });
        let input = input(
            Phase::Response,
            json!({ "sharedState": { "count": 1 } }),
            "https://api.example.com/x",
            request(),
            Some(response),
        );
        let out = run(
            r#"async function onResponse(context, url, request, response) {
                 context.sharedState.count += 1;
                 response.statusCode = 201;
                 response.body.items.push(request.queries.page);
                 return response;
               }"#,
            Phase::Response,
            &input,
            Duration::from_secs(2),
        );
        let outcome = out.result.unwrap();
        assert_eq!(outcome.value["statusCode"], 201);
        assert_eq!(outcome.value["body"]["items"], json!([1, 2, "2"]));
        assert_eq!(outcome.shared_state, json!({ "count": 2 }));
        assert!(outcome.body_changed);
    }

    #[test]
    fn bodies_convert_by_content_type() {
        assert_eq!(
            body_to_value(br#"{"a":1}"#, Some("application/json; charset=utf-8")),
            (json!({ "a": 1 }), BodyKind::Json)
        );
        assert_eq!(
            body_to_value(b"a=1&b=x+y&a=2", Some("application/x-www-form-urlencoded")),
            (json!({ "a": ["1", "2"], "b": "x y" }), BodyKind::Form)
        );
        assert_eq!(
            body_to_value(b"hello", Some("text/plain")),
            (json!("hello"), BodyKind::Text)
        );
        // Mislabelled JSON stays text rather than failing.
        assert_eq!(
            body_to_value(b"not json", Some("application/json")),
            (json!("not json"), BodyKind::Text)
        );
        assert_eq!(
            body_to_value(&[0xff, 0x00], Some("image/png")),
            (Value::Null, BodyKind::Binary)
        );
    }

    #[test]
    fn edited_bodies_are_written_back_in_their_original_form() {
        assert_eq!(
            value_to_body(&json!({ "a": 1 }), BodyKind::Json),
            br#"{"a":1}"#
        );
        // Field order is kept as the script left it.
        assert_eq!(
            value_to_body(&json!({ "b": "x y", "a": ["1", "2"] }), BodyKind::Form),
            b"b=x+y&a=1&a=2"
        );
        assert_eq!(value_to_body(&json!("plain"), BodyKind::Json), b"plain");
        assert!(value_to_body(&Value::Null, BodyKind::Text).is_empty());
    }

    #[test]
    fn headers_round_trip_including_repeats() {
        let mut headers = HeaderMap::new();
        headers.append("set-cookie", HeaderValue::from_static("a=1"));
        headers.append("set-cookie", HeaderValue::from_static("b=2"));
        headers.insert("content-type", HeaderValue::from_static("text/plain"));
        let value = headers_to_value(&headers);
        assert_eq!(
            value,
            json!({ "set-cookie": ["a=1", "b=2"], "content-type": "text/plain" })
        );
        let back = value_to_headers(&value).unwrap();
        assert_eq!(back.get_all("set-cookie").iter().count(), 2);
        assert_eq!(back["content-type"], "text/plain");
    }

    #[test]
    fn bad_headers_are_rejected_with_the_name() {
        assert_eq!(
            value_to_headers(&json!({ "bad name": "x" })).unwrap_err(),
            "\"bad name\" is not a valid header name"
        );
        assert!(value_to_headers(&json!({ "x": "line\nbreak" }))
            .unwrap_err()
            .contains("\"x\""));
        // Numbers are written as text; null removes.
        let headers = value_to_headers(&json!({ "x-count": 3, "x-gone": null })).unwrap();
        assert_eq!(headers["x-count"], "3");
        assert!(headers.get("x-gone").is_none());
    }

    #[test]
    fn queries_round_trip() {
        let value = query_to_value(Some("q=a%20b&tag=x&tag=y"));
        assert_eq!(value, json!({ "q": "a b", "tag": ["x", "y"] }));
        assert_eq!(value_to_query(&value).as_deref(), Some("q=a+b&tag=x&tag=y"));
        assert_eq!(value_to_query(&json!({})), None);
    }

    #[test]
    fn very_long_console_messages_are_cut() {
        let console = ScriptConsole::default();
        console.push(
            "r",
            "Rule",
            Phase::Request,
            "u",
            "log",
            "é".repeat(MAX_LOG_MESSAGE_CHARS + 5),
        );
        let message = &console.since(0)[0].message;
        assert!(
            message.ends_with("… (5 more characters not shown)"),
            "{}",
            &message[message.len() - 60..]
        );
        assert_eq!(
            message.chars().filter(|c| *c == 'é').count(),
            MAX_LOG_MESSAGE_CHARS
        );
        // A message at the limit is left alone.
        console.push(
            "r",
            "Rule",
            Phase::Request,
            "u",
            "log",
            "x".repeat(MAX_LOG_MESSAGE_CHARS),
        );
        assert_eq!(console.since(1)[0].message.len(), MAX_LOG_MESSAGE_CHARS);
    }

    #[test]
    fn console_keeps_order_and_answers_since() {
        let console = ScriptConsole::default();
        console.push(
            "r",
            "Rule",
            Phase::Request,
            "https://a.example/",
            "log",
            "one".into(),
        );
        console.push(
            "r",
            "Rule",
            Phase::Response,
            "https://a.example/",
            "error",
            "two".into(),
        );
        let all = console.since(0);
        assert_eq!(
            all.iter()
                .map(|e| (e.seq, e.message.as_str()))
                .collect::<Vec<_>>(),
            vec![(1, "one"), (2, "two")]
        );
        assert_eq!(console.since(1).len(), 1);
        console.clear();
        assert!(console.since(0).is_empty());
        console.push("r", "Rule", Phase::Request, "u", "log", "three".into());
        assert_eq!(
            console.since(0)[0].seq,
            3,
            "sequence numbers keep counting after a clear"
        );
    }
}
