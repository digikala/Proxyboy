//! Runs scripts: user JavaScript that inspects or changes a request or response.
//!
//! A script is plain JavaScript defining `onRequest(context, url, request)` and/or
//! `onResponse(context, url, request, response)`. Each call gets a fresh QuickJS
//! runtime: no state leaks between requests except through `reroute.store`, the
//! engine's [`KvStore`], and a runaway script is stopped by a time and memory limit.
//! Scripts have no file, network or timer access.
//!
//! `context.sharedState` is the older way to keep state: a Proxy whose properties are
//! the store's `shared.*` keys. It is deprecated; the first run of a script that touches
//! it gets a warning in the console, once per script name per app run (see
//! [`SharedStateWarnings`]).

use crate::kv::{KvError, KvStore};
use hyper::header::{HeaderMap, HeaderName, HeaderValue};
use rquickjs::function::Opt;
use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Object, Promise, Runtime};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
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
}

/// Which scripts have already been warned that `context.sharedState` is deprecated.
///
/// One per app run, owned by the pipeline and handed to every [`run`]: the warning is
/// printed the first time a script touches `sharedState` and then not again for that
/// script name until the app restarts.
#[derive(Default)]
pub struct SharedStateWarnings {
    warned: Mutex<HashSet<String>>,
}

impl SharedStateWarnings {
    /// True the first time `script_name` is seen.
    fn first_touch(&self, script_name: &str) -> bool {
        self.warned.lock().unwrap().insert(script_name.to_owned())
    }
}

const SHARED_STATE_WARNING: &str = "context.sharedState is deprecated and will be removed in a later version: use reroute.store (get, set, update, …)";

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

  // `reroute.store`: the host functions on `__store` speak JSON text; this layer turns
  // JS values into JSON and back so nested objects cross unchanged.
  const host = globalThis.__store;
  delete globalThis.__store;
  const name = (key) => String(key);
  const encode = (what, value) => {
    const json = JSON.stringify(value);
    if (json === undefined) throw new TypeError(`${what} must be a JSON value (not undefined or a function)`);
    return json;
  };
  const decode = (json) => (json === undefined ? undefined : JSON.parse(json));
  const store = {
    get: (key) => decode(host.get(name(key))),
    set: (key, value, options) => {
      const ttl = options?.ttl;
      if (ttl !== undefined && !(typeof ttl === 'number' && Number.isFinite(ttl) && ttl >= 0)) {
        throw new TypeError('reroute.store.set: ttl must be a number of seconds');
      }
      host.set(name(key), encode('reroute.store.set: the value', value), ttl ?? null);
    },
    update: (key, callback) => {
      if (typeof callback !== 'function') throw new TypeError('reroute.store.update: the second argument must be a function');
      return decode(host.update(name(key), (json) => encode('reroute.store.update: the callback result', callback(decode(json)))));
    },
    increment: (key, by) => host.increment(name(key), by === undefined ? 1 : Number(by)),
    delete: (key) => host.delete(name(key)),
    keys: (prefix) => host.keys(prefix === undefined ? '' : name(prefix)),
    clear: () => host.clear(),
  };
  globalThis.reroute = Object.freeze({ store: Object.freeze(store) });

  // `context.sharedState`: the `shared.*` keys as one object, deprecated.
  globalThis.__sharedState = (context) => {
    const scriptName = typeof context.scriptName === 'string' ? context.scriptName : '';
    let touched = false;
    const touch = () => {
      if (touched) return;
      touched = true;
      if (host.firstTouch(scriptName)) console.warn(host.sharedStateWarning);
    };
    const at = (key) => `shared.${key}`;
    const proxy = new Proxy({}, {
      get: (_, key) => { touch(); return typeof key === 'string' ? store.get(at(key)) : undefined; },
      set: (_, key, value) => {
        touch();
        if (value === undefined) store.delete(at(key)); else store.set(at(key), value);
        return true;
      },
      deleteProperty: (_, key) => { touch(); store.delete(at(key)); return true; },
      has: (_, key) => { touch(); return typeof key === 'string' && store.get(at(key)) !== undefined; },
      ownKeys: () => { touch(); return store.keys('shared.').map((key) => key.slice('shared.'.length)); },
      getOwnPropertyDescriptor: (_, key) => {
        touch();
        const value = typeof key === 'string' ? store.get(at(key)) : undefined;
        return value === undefined ? undefined : { value, writable: true, enumerable: true, configurable: true };
      },
    });
    Object.defineProperty(context, 'sharedState', {
      enumerable: true,
      get: () => proxy,
      set: () => { throw new TypeError('context.sharedState cannot be replaced: set its properties one at a time, or use reroute.store'); },
    });
  };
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
  if (input.context === null || typeof input.context !== 'object') input.context = {};
  __sharedState(input.context);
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
    return JSON.stringify({ ok: true, value: result, bodyChanged: bodyAfter !== bodyBefore, logs: __logs });
  } catch (error) {
    const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
    return JSON.stringify({ ok: false, error: message, logs: __logs });
  }
};
"#;

/// Runs `code` for one phase. Blocks for up to `timeout`; call it from a blocking task.
///
/// `input` is `{ phase, context, url, request, response }`; `context.scriptName` names
/// the script in the deprecation warning. `kv` is what `reroute.store` and
/// `context.sharedState` read and write.
pub fn run(
    code: &str,
    phase: Phase,
    input: &Value,
    timeout: Duration,
    kv: &Arc<KvStore>,
    warnings: &Arc<SharedStateWarnings>,
) -> RunOutput {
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
        install_store(&ctx, kv, warnings)
            .catch(&ctx)
            .map_err(|e| e.to_string())?;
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
        })
    } else {
        Err(parsed["error"]
            .as_str()
            .unwrap_or("The script failed")
            .to_string())
    };
    RunOutput { result, logs }
}

// ---------------------------------------------------------------- the store in scripts

/// Why a script's `update` callback did not produce a value to store.
enum UpdateFailure {
    Kv(KvError),
    Js(rquickjs::Error),
}

impl From<KvError> for UpdateFailure {
    fn from(err: KvError) -> Self {
        UpdateFailure::Kv(err)
    }
}

/// A store error becomes a thrown JS `Error` carrying its message, so an uncaught one
/// shows up in the script console as "Error: The value of ... is too large".
fn throw_kv<'js>(ctx: &Ctx<'js>, err: KvError) -> rquickjs::Error {
    Exception::throw_message(ctx, &err.to_string())
}

/// Puts the host side of `reroute.store` on `globalThis.__store`; the prelude wraps it
/// and removes the global. Values travel as JSON text in both directions. `get` answers
/// `undefined` for an absent key, the rest map one to one onto [`KvStore`].
///
/// `update` calls the script's callback while the store is locked. A run is single
/// threaded, so that is safe as long as the callback does not use the store itself,
/// which would deadlock: every function refuses while a callback is running.
fn install_store<'js>(
    ctx: &Ctx<'js>,
    store: &Arc<KvStore>,
    warnings: &Arc<SharedStateWarnings>,
) -> rquickjs::Result<()> {
    // The closures must own what they use: the engine wants them to outlive any `'js`.
    let in_update = Rc::new(Cell::new(false));
    let guard = |ctx: &Ctx<'js>, in_update: &Cell<bool>| -> rquickjs::Result<()> {
        if in_update.get() {
            return Err(Exception::throw_message(
                ctx,
                "reroute.store cannot be used inside an update callback",
            ));
        }
        Ok(())
    };
    let host = Object::new(ctx.clone())?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "get",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, key: String| {
            guard(&ctx, &busy)?;
            Ok::<_, rquickjs::Error>(kv.get(&key).map(|value| value.to_string()))
        })?,
    )?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "set",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, key: String, json: String, ttl: Option<f64>| {
                guard(&ctx, &busy)?;
                let value = parse_json(&ctx, &json)?;
                // The prelude checked for a finite, non-negative number; a huge one saturates.
                let ttl = ttl
                    .map(|seconds| Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX));
                kv.set(&key, value, ttl).map_err(|err| throw_kv(&ctx, err))
            },
        )?,
    )?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "update",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, key: String, callback: Function<'js>| {
                guard(&ctx, &busy)?;
                busy.set(true);
                let result = kv.try_update(&key, |current| {
                    let current = current.map(|value| value.to_string());
                    let next: String = callback.call((current,)).map_err(UpdateFailure::Js)?;
                    parse_json(&ctx, &next).map_err(UpdateFailure::Js)
                });
                busy.set(false);
                match result {
                    Ok(value) => Ok(value.to_string()),
                    Err(UpdateFailure::Kv(err)) => Err(throw_kv(&ctx, err)),
                    Err(UpdateFailure::Js(err)) => Err(err),
                }
            },
        )?,
    )?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "increment",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, key: String, by: f64| {
            guard(&ctx, &busy)?;
            kv.increment(&key, by).map_err(|err| throw_kv(&ctx, err))
        })?,
    )?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "delete",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, key: String| {
            guard(&ctx, &busy)?;
            Ok::<_, rquickjs::Error>(kv.delete(&key))
        })?,
    )?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "keys",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, prefix: Opt<String>| {
            guard(&ctx, &busy)?;
            Ok::<_, rquickjs::Error>(kv.keys(prefix.0.as_deref().unwrap_or("")))
        })?,
    )?;

    let busy = Rc::clone(&in_update);
    let kv = Arc::clone(store);
    host.set(
        "clear",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>| {
            guard(&ctx, &busy)?;
            kv.clear();
            Ok::<_, rquickjs::Error>(())
        })?,
    )?;

    let warnings = Arc::clone(warnings);
    host.set(
        "firstTouch",
        Function::new(ctx.clone(), move |script_name: String| {
            warnings.first_touch(&script_name)
        })?,
    )?;
    host.set("sharedStateWarning", SHARED_STATE_WARNING)?;

    ctx.globals().set("__store", host)
}

/// JSON text the prelude produced back into a value; a failure is a bug, but a thrown
/// error beats a crash.
fn parse_json<'js>(ctx: &Ctx<'js>, json: &str) -> rquickjs::Result<Value> {
    serde_json::from_str(json).map_err(|err| {
        Exception::throw_message(
            ctx,
            &format!("reroute.store got a value that is not JSON: {err}"),
        )
    })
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

    /// Runs `code` as the script "Test" against `kv`, warnings tracked in `warnings`.
    fn run_with(
        code: &str,
        kv: &Arc<KvStore>,
        warnings: &Arc<SharedStateWarnings>,
        script_name: &str,
    ) -> RunOutput {
        let input = input(
            Phase::Request,
            json!({ "scriptName": script_name }),
            "https://api.example.com/v1/users?page=2",
            request(),
            None,
        );
        run(
            code,
            Phase::Request,
            &input,
            Duration::from_secs(2),
            kv,
            warnings,
        )
    }

    fn run_request(code: &str) -> RunOutput {
        run_with(code, &Arc::new(KvStore::new()), &Arc::default(), "Test")
    }

    /// Runs `code` in a fresh store and returns the store with the output.
    fn run_in_store(code: &str) -> (Arc<KvStore>, RunOutput) {
        let kv = Arc::new(KvStore::new());
        let out = run_with(code, &kv, &Arc::default(), "Test");
        (kv, out)
    }

    fn logs_of(out: &RunOutput) -> Vec<(&str, &str)> {
        out.logs
            .iter()
            .map(|(level, message)| (level.as_str(), message.as_str()))
            .collect()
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
            &Arc::new(KvStore::new()),
            &Arc::default(),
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
    fn response_handler_sees_both_objects_and_shared_state_lands_in_the_store() {
        let kv = Arc::new(KvStore::new());
        kv.set("shared.count", json!(1), None).unwrap();
        let response = json!({ "statusCode": 200, "headers": { "content-type": "application/json" }, "body": { "items": [1, 2] } });
        let input = input(
            Phase::Response,
            json!({ "scriptName": "Test" }),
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
            &kv,
            &Arc::default(),
        );
        let outcome = out.result.unwrap();
        assert_eq!(outcome.value["statusCode"], 201);
        assert_eq!(outcome.value["body"]["items"], json!([1, 2, "2"]));
        assert_eq!(kv.get("shared.count"), Some(json!(2)));
        assert!(outcome.body_changed);
    }

    // ------------------------------------------------------------ reroute.store

    #[test]
    fn store_get_and_set_cross_as_json_and_absent_reads_as_undefined() {
        let (kv, out) = run_in_store(
            r#"function onRequest() {
                 console.log(reroute.store.get("missing"));
                 reroute.store.set("user", { name: "Ada", tags: ["a", "b"], nested: { ok: true } });
                 reroute.store.set("n", 3);
                 reroute.store.set("nothing", null);
                 const user = reroute.store.get("user");
                 console.log(user.name, user.tags.length, user.nested.ok, reroute.store.get("n") + 1, reroute.store.get("nothing"));
               }"#,
        );
        out.result.as_ref().unwrap();
        assert_eq!(
            logs_of(&out),
            vec![("log", "undefined"), ("log", "Ada 2 true 4 null")]
        );
        assert_eq!(
            kv.get("user"),
            Some(json!({ "name": "Ada", "tags": ["a", "b"], "nested": { "ok": true } }))
        );
        assert_eq!(kv.get("n"), Some(json!(3)));
        assert_eq!(kv.get("nothing"), Some(Value::Null));
    }

    #[test]
    fn store_set_takes_a_ttl_in_seconds() {
        let (kv, out) = run_in_store(
            r#"function onRequest() {
                 reroute.store.set("token", "t", { ttl: 3600 });
                 reroute.store.set("gone", "x", { ttl: 0 });
                 console.log(reroute.store.get("gone"));
               }"#,
        );
        out.result.as_ref().unwrap();
        assert_eq!(logs_of(&out), vec![("log", "undefined")]);
        let entry = kv.entries("token").remove(0);
        let expires = entry.expires.expect("a ttl was given");
        assert!((3_599_000..=3_601_000).contains(&(expires - entry.updated)));
        assert_eq!(kv.get("gone"), None);
        // Not a number of seconds: refused before anything is stored.
        let (kv, out) =
            run_in_store(r#"function onRequest() { reroute.store.set("k", 1, { ttl: "soon" }); }"#);
        assert_eq!(
            out.result.unwrap_err(),
            "TypeError: reroute.store.set: ttl must be a number of seconds"
        );
        assert!(kv.is_empty());
    }

    #[test]
    fn store_update_runs_the_callback_on_the_current_value_and_stores_its_result() {
        let (kv, out) = run_in_store(
            r#"function onRequest() {
                 const first = reroute.store.update("hits", (n) => (n ?? 0) + 1);
                 const second = reroute.store.update("hits", (n) => n + 1);
                 const list = reroute.store.update("list", (l) => [...(l ?? []), "x"]);
                 console.log(first, second, JSON.stringify(list));
               }"#,
        );
        out.result.as_ref().unwrap();
        assert_eq!(logs_of(&out), vec![("log", "1 2 [\"x\"]")]);
        assert_eq!(kv.get("hits"), Some(json!(2)));
        assert_eq!(kv.get("list"), Some(json!(["x"])));
    }

    #[test]
    fn store_update_callback_errors_propagate_and_leave_the_key_alone() {
        let (kv, out) = run_in_store(
            r#"function onRequest() {
                 reroute.store.set("k", 1);
                 try {
                   reroute.store.update("k", () => { throw new RangeError("boom"); });
                 } catch (e) {
                   console.log(`${e.name}: ${e.message}`, reroute.store.get("k"));
                 }
                 // Nothing to store: refused rather than written as null.
                 try { reroute.store.update("k", () => undefined); } catch (e) { console.log(e.message); }
                 // The store is locked while the callback runs; using it there is refused.
                 try { reroute.store.update("k", () => reroute.store.get("k")); } catch (e) { console.log(e.message); }
                 reroute.store.update("k", () => { throw new Error("uncaught"); });
               }"#,
        );
        assert_eq!(out.result.as_ref().unwrap_err(), "Error: uncaught");
        assert_eq!(
            logs_of(&out),
            vec![
                ("log", "RangeError: boom 1"),
                ("log", "reroute.store.update: the callback result must be a JSON value (not undefined or a function)"),
                ("log", "reroute.store cannot be used inside an update callback"),
            ]
        );
        assert_eq!(kv.get("k"), Some(json!(1)));
    }

    #[test]
    fn store_increment_delete_keys_and_clear() {
        let (kv, out) = run_in_store(
            r#"function onRequest() {
                 console.log(reroute.store.increment("hits"), reroute.store.increment("hits", 2.5), reroute.store.increment("down", -1));
                 reroute.store.set("session:a", 1);
                 reroute.store.set("session:b", 2);
                 reroute.store.set("other", 3);
                 console.log(JSON.stringify(reroute.store.keys("session:")), reroute.store.keys().length);
                 console.log(reroute.store.delete("other"), reroute.store.delete("other"), reroute.store.keys().length);
                 try { reroute.store.increment("session:a", "x"); } catch (e) { console.log(e.message); }
                 reroute.store.set("text", "t");
                 try { reroute.store.increment("text"); } catch (e) { console.log(e.message); }
                 reroute.store.clear();
                 console.log(reroute.store.keys().length);
               }"#,
        );
        out.result.as_ref().unwrap();
        assert_eq!(
            logs_of(&out),
            vec![
                ("log", "1 3.5 -1"),
                ("log", "[\"session:a\",\"session:b\"] 5"),
                ("log", "true false 4"),
                ("log", "The value of \"session:a\" is not a number"),
                ("log", "The value of \"text\" is not a number"),
                ("log", "0"),
            ]
        );
        assert!(kv.is_empty());
    }

    #[test]
    fn a_store_error_is_thrown_with_its_message() {
        let (kv, out) = run_in_store(
            r#"function onRequest() {
                 reroute.store.set("small", 1);
                 reroute.store.set("big", "x".repeat(300 * 1024));
               }"#,
        );
        let message = out.result.unwrap_err();
        assert!(
            message.starts_with("Error: The value of \"big\" is 307202 bytes; the store keeps at most 256 KB per key"),
            "{message}"
        );
        assert_eq!(kv.get("small"), Some(json!(1)));
        assert_eq!(kv.get("big"), None);
    }

    #[test]
    fn the_store_global_cannot_be_replaced() {
        let out = run_request(
            r#"function onRequest() {
                 try { reroute.store = null; } catch (e) { console.log(e.name); }
                 try { reroute.store.get = null; } catch (e) { console.log(e.name); }
                 console.log(typeof reroute.store.get);
               }"#,
        );
        out.result.as_ref().unwrap();
        assert_eq!(
            logs_of(&out),
            vec![
                ("log", "TypeError"),
                ("log", "TypeError"),
                ("log", "function")
            ]
        );
    }

    // ------------------------------------------------------------ context.sharedState

    #[test]
    fn shared_state_properties_are_store_keys_under_the_shared_prefix() {
        let kv = Arc::new(KvStore::new());
        let warnings = Arc::default();
        let code = r#"function onRequest(context) {
                 context.sharedState.count = (context.sharedState.count ?? 0) + 1;
                 context.sharedState.count += 1;
               }"#;
        run_with(code, &kv, &warnings, "A").result.unwrap();
        assert_eq!(kv.get("shared.count"), Some(json!(2)));
        run_with(code, &kv, &warnings, "A").result.unwrap();
        assert_eq!(kv.get("shared.count"), Some(json!(4)));

        // Objects, `in`, `delete`, enumeration and JSON all go through the store.
        let out = run_with(
            r#"function onRequest(context) {
                 const state = context.sharedState;
                 state.user = { name: "Ada" };
                 state.user.name = "Bob"; // a nested write is lost: the object is a copy
                 console.log(state.user.name, "count" in state, "nope" in state);
                 state.user = { ...state.user, name: "Bob" };
                 console.log(Object.keys(state).join(","), JSON.stringify(state));
                 delete state.count;
                 state.gone = undefined;
                 console.log(Object.keys(state).join(","));
               }"#,
            &kv,
            &warnings,
            "A",
        );
        out.result.as_ref().unwrap();
        assert_eq!(
            logs_of(&out),
            vec![
                ("log", "Ada true false"),
                (
                    "log",
                    "count,user {\"count\":4,\"user\":{\"name\":\"Bob\"}}"
                ),
                ("log", "user"),
            ]
        );
        assert_eq!(kv.keys(""), vec!["shared.user".to_string()]);
    }

    #[test]
    fn replacing_shared_state_as_a_whole_is_refused() {
        let (kv, out) = run_in_store(
            r#"function onRequest(context) {
                 context.sharedState.a = 1;
                 context.sharedState = { b: 2 };
               }"#,
        );
        assert_eq!(
            out.result.unwrap_err(),
            "TypeError: context.sharedState cannot be replaced: set its properties one at a time, or use reroute.store"
        );
        assert_eq!(kv.keys(""), vec!["shared.a".to_string()]);
    }

    #[test]
    fn the_deprecation_warning_is_printed_once_per_script_name() {
        let kv = Arc::new(KvStore::new());
        let warnings = Arc::new(SharedStateWarnings::default());
        let touches = r#"function onRequest(context) {
                 context.sharedState.n = 1;
                 context.sharedState.n;
                 console.log("ran");
               }"#;
        let out = run_with(touches, &kv, &warnings, "A");
        assert_eq!(
            logs_of(&out),
            vec![("warn", SHARED_STATE_WARNING), ("log", "ran")],
            "warned once although sharedState was touched twice"
        );
        let out = run_with(touches, &kv, &warnings, "A");
        assert_eq!(
            logs_of(&out),
            vec![("log", "ran")],
            "not again for the same script"
        );
        let out = run_with(touches, &kv, &warnings, "B");
        assert_eq!(
            logs_of(&out),
            vec![("warn", SHARED_STATE_WARNING), ("log", "ran")],
            "another script gets its own warning"
        );
        // A script that leaves sharedState alone is not warned.
        let out = run_with(
            "function onRequest() { reroute.store.set('x', 1); }",
            &kv,
            &warnings,
            "C",
        );
        assert!(out.logs.is_empty());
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
