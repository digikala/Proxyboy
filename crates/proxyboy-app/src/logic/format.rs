//! Sizes, times, bodies and the text of the copy actions. Ported from `src/lib/format.ts`.
//! format.ts has no test file; the cases below pin the strings the copy actions, the
//! flow table and the mock editor depend on.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{TimeZone, Timelike};
use proxyboy_core::flow::{BodyData, Header};
use proxyboy_core::FlowDetail;
use serde_json::Value;

/// `Number.prototype.toFixed`: the exact decimal value of the double, rounded half up.
/// Rust's `{:.n}` rounds an exact tie to even (1.25 gives "1.2", JavaScript "1.3").
pub fn to_fixed(x: f64, digits: usize) -> String {
    // A double below 2^53 has at most 52 fractional digits, so 60 shows it whole.
    let exact = format!("{:.60}", x.abs());
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, ""));
    let mut kept: Vec<u8> = int.bytes().chain(frac.bytes().take(digits)).collect();
    if frac.as_bytes().get(digits).is_some_and(|d| *d >= b'5') {
        let mut i = kept.len();
        loop {
            if i == 0 {
                kept.insert(0, b'1');
                break;
            }
            i -= 1;
            if kept[i] == b'9' {
                kept[i] = b'0';
            } else {
                kept[i] += 1;
                break;
            }
        }
    }
    let split = kept.len() - digits;
    let (int, frac) = kept.split_at(split);
    let mut out = String::new();
    // JavaScript prints "-0.0" as "0.0" but "-0.04" as "-0.0".
    if x < 0.0 {
        out.push('-');
    }
    out.push_str(std::str::from_utf8(int).unwrap_or("0"));
    if digits > 0 {
        out.push('.');
        out.push_str(std::str::from_utf8(frac).unwrap_or(""));
    }
    out
}

pub fn format_bytes(bytes: Option<u64>) -> String {
    let Some(bytes) = bytes else {
        return String::new();
    };
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes < 1024 * 1024 {
        let digits = if bytes < 10240 { 1 } else { 0 };
        return format!("{} KB", to_fixed(bytes as f64 / 1024.0, digits));
    }
    format!("{} MB", to_fixed(bytes as f64 / 1024.0 / 1024.0, 1))
}

pub fn format_duration(ms: Option<u64>) -> String {
    let Some(ms) = ms else {
        return String::new();
    };
    if ms < 1000 {
        return format!("{ms} ms");
    }
    format!("{} s", to_fixed(ms as f64 / 1000.0, 2))
}

/// `HH:MM:SS.mmm` of an instant in the given time zone. The TypeScript reads the
/// machine's zone; [`format_clock_local`] does the same here.
pub fn format_clock<Tz: TimeZone>(epoch_ms: u64, zone: &Tz) -> String {
    let Some(utc) = chrono::DateTime::from_timestamp_millis(epoch_ms as i64) else {
        return String::new();
    };
    let t = utc.with_timezone(zone);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        t.hour(),
        t.minute(),
        t.second(),
        t.nanosecond() / 1_000_000
    )
}

pub fn format_clock_local(epoch_ms: u64) -> String {
    format_clock(epoch_ms, &chrono::Local)
}

pub fn header_value(headers: &[Header], name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    headers
        .iter()
        .find(|h| h.name.to_lowercase() == lower)
        .map(|h| h.value.clone())
}

/// `Http` is a raw HTTP message: start line, headers, blank line, body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyLanguage {
    Json,
    Xml,
    Html,
    Javascript,
    Css,
    Http,
    Text,
}

pub fn language_for(content_type: Option<&str>, text: Option<&str>) -> BodyLanguage {
    let kind = content_type.unwrap_or("").to_lowercase();
    if kind.contains("json") {
        return BodyLanguage::Json;
    }
    if kind.contains("html") {
        return BodyLanguage::Html;
    }
    if kind.contains("xml") {
        return BodyLanguage::Xml;
    }
    if kind.contains("javascript") || kind.contains("ecmascript") {
        return BodyLanguage::Javascript;
    }
    if kind.contains("css") {
        return BodyLanguage::Css;
    }
    // Servers often mislabel JSON as text/plain. (`trimStart` also drops a byte order mark.)
    let head = text.and_then(|t| {
        t.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .chars()
            .next()
    });
    if head == Some('{') || head == Some('[') {
        return BodyLanguage::Json;
    }
    BodyLanguage::Text
}

/// `Number.prototype.toString` for a finite double.
fn js_number(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let negative = x < 0.0;
    // Shortest round-trip digits and exponent: "1.2345e-7".
    let sci = format!("{:e}", x.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp.parse::<i32>().unwrap_or(0) + 1;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let sign = if e < 0 { '-' } else { '+' };
        if k == 1 {
            format!("{digits}e{sign}{}", e.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs())
        }
    };
    if negative {
        format!("-{body}")
    } else {
        body
    }
}

/// An array index as a property key: "0", "17", never "01" or "-1".
fn is_array_index(key: &str) -> bool {
    key.parse::<u32>()
        .is_ok_and(|n| n != u32::MAX && n.to_string() == key)
}

fn write_json(value: &Value, depth: usize, out: &mut String) {
    let indent = |out: &mut String, depth: usize| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&js_number(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => out.push_str(&Value::String(s.clone()).to_string()),
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(out, depth + 1);
                write_json(item, depth + 1, out);
            }
            indent(out, depth);
            out.push(']');
        }
        Value::Object(map) if map.is_empty() => out.push_str("{}"),
        Value::Object(map) => {
            // A JavaScript object lists array-index keys first, in numeric order.
            let mut indexed: Vec<(&String, &Value)> =
                map.iter().filter(|(k, _)| is_array_index(k)).collect();
            indexed.sort_by_key(|(k, _)| k.parse::<u32>().unwrap_or(0));
            let others = map.iter().filter(|(k, _)| !is_array_index(k));
            out.push('{');
            for (i, (key, item)) in indexed.into_iter().chain(others).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                indent(out, depth + 1);
                out.push_str(&Value::String(key.clone()).to_string());
                out.push_str(": ");
                write_json(item, depth + 1, out);
            }
            indent(out, depth);
            out.push('}');
        }
    }
}

/// Pretty-prints JSON; returns the input untouched when it does not parse.
pub fn pretty_json(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(value) => {
            let mut out = String::new();
            write_json(&value, 0, &mut out);
            out
        }
        Err(_) => text.to_string(),
    }
}

pub fn pretty_body(text: &str, language: BodyLanguage) -> String {
    if language == BodyLanguage::Json {
        pretty_json(text)
    } else {
        text.to_string()
    }
}

fn pairs(iter: url::form_urlencoded::Parse<'_>) -> Vec<Header> {
    iter.map(|(name, value)| Header {
        name: name.into_owned(),
        value: value.into_owned(),
    })
    .collect()
}

pub fn parse_query(url: &str) -> Vec<Header> {
    match url::Url::parse(url) {
        Ok(parsed) => pairs(url::form_urlencoded::parse(
            parsed.query().unwrap_or("").as_bytes(),
        )),
        Err(_) => Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CookieKind {
    Request,
    Response,
}

pub fn parse_cookies(headers: &[Header], kind: CookieKind) -> Vec<Header> {
    let mut out = Vec::new();
    let mut push = |part: &str| {
        if let Some(eq) = part.find('=').filter(|eq| *eq > 0) {
            out.push(Header {
                name: part[..eq].trim().to_string(),
                value: part[eq + 1..].trim().to_string(),
            });
        }
    };
    for h in headers {
        let name = h.name.to_lowercase();
        if kind == CookieKind::Request && name == "cookie" {
            for part in h.value.split(';') {
                push(part);
            }
        }
        if kind == CookieKind::Response && name == "set-cookie" {
            push(&h.value);
        }
    }
    out
}

/// `new URLSearchParams(text)`: one leading "?" is dropped.
pub fn parse_form(text: &str) -> Vec<Header> {
    let text = text.strip_prefix('?').unwrap_or(text);
    pairs(url::form_urlencoded::parse(text.as_bytes()))
}

pub fn body_text(body: Option<&BodyData>) -> String {
    let Some(body) = body else {
        return String::new();
    };
    if let Some(text) = &body.text {
        return text.clone();
    }
    if body.base64.as_deref().is_some_and(|b| !b.is_empty()) {
        format!("<binary data, {}>", format_bytes(Some(body.size)))
    } else {
        String::new()
    }
}

fn header_lines(headers: &[Header]) -> String {
    headers
        .iter()
        .map(|h| format!("{}: {}", h.name, h.value))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn raw_request(flow: &FlowDetail) -> String {
    let s = &flow.summary;
    let head = format!("{} {} {}", s.method, s.path, s.http_version);
    format!(
        "{head}\n{}\n\n{}",
        header_lines(&flow.request_headers),
        body_text(flow.request_body.as_ref())
    )
}

pub fn raw_response(flow: &FlowDetail) -> String {
    let s = &flow.summary;
    let Some(status) = s.status else {
        return String::new();
    };
    let text = flow
        .status_text
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| format!(" {t}"))
        .unwrap_or_default();
    let head = format!("{} {status}{text}", s.http_version);
    format!(
        "{head}\n{}\n\n{}",
        header_lines(&flow.response_headers),
        body_text(flow.response_body.as_ref())
    )
}

/// Response as an editable mock file: status line, headers, blank line, body.
pub fn to_http_message(flow: &FlowDetail) -> String {
    // Lengths and encodings are recomputed by the proxy when the mock is served.
    const SKIP: [&str; 4] = [
        "content-length",
        "content-encoding",
        "transfer-encoding",
        "connection",
    ];
    let body = flow
        .response_body
        .as_ref()
        .and_then(|b| b.text.as_deref())
        .unwrap_or("");
    let language = language_for(flow.summary.response_content_type.as_deref(), Some(body));
    let mut lines = vec![format!(
        "HTTP/1.1 {} {}",
        flow.summary.status.unwrap_or(200),
        flow.status_text.as_deref().unwrap_or("OK")
    )];
    lines.extend(
        flow.response_headers
            .iter()
            .filter(|h| !SKIP.contains(&h.name.to_lowercase().as_str()))
            .map(|h| format!("{}: {}", h.name, h.value)),
    );
    lines.push(String::new());
    lines.push(pretty_body(body, language));
    lines.join("\n")
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn to_curl(flow: &FlowDetail) -> String {
    let mut parts = vec![format!(
        "curl -X {} {}",
        flow.summary.method,
        shell_quote(&flow.summary.url)
    )];
    // curl sets these itself; repeating them breaks compressed or resized requests.
    const SKIP: [&str; 4] = ["host", "content-length", "accept-encoding", "connection"];
    for h in &flow.request_headers {
        if h.name.starts_with(':') || SKIP.contains(&h.name.to_lowercase().as_str()) {
            continue;
        }
        parts.push(format!(
            "-H {}",
            shell_quote(&format!("{}: {}", h.name, h.value))
        ));
    }
    if let Some(text) = flow
        .request_body
        .as_ref()
        .and_then(|b| b.text.as_deref())
        .filter(|t| !t.is_empty())
    {
        parts.push(format!("--data-raw {}", shell_quote(text)));
    }
    parts.push("--compressed".into());
    parts.join(" \\\n  ")
}

/// A short id in the shape of the web UI's (`crypto.randomUUID()` without dashes, cut to 12
/// characters): 12 hex characters, from the clock, a counter and the process's hasher key.
pub fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write(&nanos.to_le_bytes());
    hasher.write(&COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    format!("{:016x}", hasher.finish())[..12].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::flow::{FlowSource, FlowState};
    use proxyboy_core::FlowSummary;

    fn header(name: &str, value: &str) -> Header {
        Header {
            name: name.into(),
            value: value.into(),
        }
    }

    fn detail() -> FlowDetail {
        FlowDetail {
            summary: FlowSummary {
                id: 1,
                method: "POST".into(),
                url: "https://a.test/x?y=1".into(),
                scheme: "https".into(),
                host: "a.test".into(),
                path: "/x?y=1".into(),
                client: "test".into(),
                client_addr: "127.0.0.1".into(),
                status: Some(201),
                state: FlowState::Completed,
                started_at: 0,
                duration_ms: Some(1),
                request_size: 0,
                response_size: Some(0),
                request_content_type: None,
                response_content_type: Some("application/json".into()),
                http_version: "HTTP/1.1".into(),
                source: FlowSource::Proxy,
                tags: vec![],
                rule_ids: vec![],
                is_websocket: false,
                error: None,
            },
            request_headers: vec![
                header("Host", "a.test"),
                header(":authority", "a.test"),
                header("Content-Length", "7"),
                header("Content-Type", "text/plain"),
                header("X-Note", "it's"),
            ],
            response_headers: vec![
                header("Content-Type", "application/json"),
                header("Content-Length", "13"),
                header("Content-Encoding", "gzip"),
                header("X-Id", "7"),
            ],
            request_body: Some(BodyData {
                text: Some("a'b".into()),
                base64: None,
                size: 3,
                truncated: false,
            }),
            response_body: Some(BodyData {
                text: Some("{\"a\":[1,2],\"b\":{}}".into()),
                base64: None,
                size: 18,
                truncated: false,
            }),
            status_text: Some("Created".into()),
            upstream_url: None,
            requested_url: None,
        }
    }

    #[test]
    fn format_bytes_reads_in_b_kb_and_mb() {
        assert_eq!(format_bytes(None), "");
        assert_eq!(format_bytes(Some(0)), "0 B");
        assert_eq!(format_bytes(Some(1023)), "1023 B");
        assert_eq!(format_bytes(Some(1024)), "1.0 KB");
        assert_eq!(format_bytes(Some(10239)), "10.0 KB");
        assert_eq!(format_bytes(Some(10240)), "10 KB");
        assert_eq!(format_bytes(Some(1024 * 1024 - 1)), "1024 KB");
        assert_eq!(format_bytes(Some(1024 * 1024)), "1.0 MB");
        assert_eq!(format_bytes(Some(5 * 1024 * 1024 + 300_000)), "5.3 MB");
    }

    #[test]
    fn format_bytes_rounds_a_tie_up_as_to_fixed_does() {
        // 1280 / 1024 = 1.25 exactly: JavaScript's toFixed(1) says 1.3, Rust's {:.1} 1.2.
        assert_eq!(format_bytes(Some(1280)), "1.3 KB");
        // 10.5 KB: toFixed(0) says 11.
        assert_eq!(format_bytes(Some(10752)), "11 KB");
        assert_eq!(format_bytes(Some(1024 * 1024 + 1024 * 1024 / 8)), "1.1 MB");
    }

    #[test]
    fn format_duration_reads_in_ms_and_s() {
        assert_eq!(format_duration(None), "");
        assert_eq!(format_duration(Some(0)), "0 ms");
        assert_eq!(format_duration(Some(999)), "999 ms");
        assert_eq!(format_duration(Some(1000)), "1.00 s");
        assert_eq!(format_duration(Some(1234)), "1.23 s");
        // 1.125 is exact in binary: a tie, rounded up. 1.005 is just under, so it is not.
        assert_eq!(format_duration(Some(1125)), "1.13 s");
        assert_eq!(format_duration(Some(1005)), "1.00 s");
        assert_eq!(format_duration(Some(12_000)), "12.00 s");
    }

    #[test]
    fn to_fixed_matches_javascript() {
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(9.96, 1), "10.0");
        assert_eq!(to_fixed(0.0, 2), "0.00");
        assert_eq!(to_fixed(1.45, 1), "1.4");
    }

    #[test]
    fn format_clock_is_hours_to_milliseconds_in_the_zone() {
        let utc = chrono::Utc;
        assert_eq!(format_clock(0, &utc), "00:00:00.000");
        assert_eq!(
            format_clock(((13 * 60 + 5) * 60 + 9) * 1000 + 7, &utc),
            "13:05:09.007"
        );
        let plus_two = chrono::FixedOffset::east_opt(2 * 3600).unwrap();
        assert_eq!(
            format_clock(23 * 3600 * 1000 + 45, &plus_two),
            "01:00:00.045"
        );
    }

    #[test]
    fn header_value_ignores_case() {
        let headers = [header("Content-Type", "x")];
        assert_eq!(header_value(&headers, "content-type"), Some("x".into()));
        assert_eq!(header_value(&headers, "accept"), None);
    }

    #[test]
    fn language_for_reads_the_content_type_then_the_first_character() {
        assert_eq!(
            language_for(Some("application/json"), None),
            BodyLanguage::Json
        );
        assert_eq!(language_for(Some("text/html"), None), BodyLanguage::Html);
        assert_eq!(
            language_for(Some("application/xml"), None),
            BodyLanguage::Xml
        );
        assert_eq!(language_for(Some("image/svg+xml"), None), BodyLanguage::Xml);
        assert_eq!(
            language_for(Some("text/javascript"), None),
            BodyLanguage::Javascript
        );
        assert_eq!(
            language_for(Some("application/ecmascript"), None),
            BodyLanguage::Javascript
        );
        assert_eq!(language_for(Some("text/css"), None), BodyLanguage::Css);
        assert_eq!(
            language_for(Some("text/plain"), Some("  \n{\"a\":1}")),
            BodyLanguage::Json
        );
        assert_eq!(language_for(None, Some("[1]")), BodyLanguage::Json);
        assert_eq!(language_for(None, Some("hello")), BodyLanguage::Text);
        assert_eq!(language_for(None, None), BodyLanguage::Text);
    }

    #[test]
    fn pretty_json_prints_with_two_spaces_and_leaves_bad_input_alone() {
        assert_eq!(
            pretty_json("{\"a\":[1,2],\"b\":{},\"c\":[]}"),
            "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {},\n  \"c\": []\n}"
        );
        assert_eq!(pretty_json("{oops"), "{oops");
        assert_eq!(pretty_json(""), "");
    }

    #[test]
    fn pretty_json_writes_numbers_and_keys_as_javascript_does() {
        assert_eq!(
            pretty_json("[1.0, 1e21, 1.5e-7, 0.1, -0.0, 123456789012]"),
            "[\n  1,\n  1e+21,\n  1.5e-7,\n  0.1,\n  0,\n  123456789012\n]"
        );
        assert_eq!(
            pretty_json("{\"b\":1,\"2\":2,\"a\":3,\"1\":4}"),
            "{\n  \"1\": 4,\n  \"2\": 2,\n  \"b\": 1,\n  \"a\": 3\n}"
        );
        assert_eq!(pretty_json("\"a\\u0001\\n\""), "\"a\\u0001\\n\"");
    }

    #[test]
    fn pretty_body_only_touches_json() {
        assert_eq!(
            pretty_body("{\"a\":1}", BodyLanguage::Json),
            "{\n  \"a\": 1\n}"
        );
        assert_eq!(pretty_body("{\"a\":1}", BodyLanguage::Text), "{\"a\":1}");
    }

    #[test]
    fn parse_query_decodes_the_pairs() {
        assert_eq!(
            parse_query("https://a.test/x?a=1&b=x%20y&c=p+q&d"),
            vec![
                header("a", "1"),
                header("b", "x y"),
                header("c", "p q"),
                header("d", "")
            ]
        );
        assert!(parse_query("not a url").is_empty());
        assert!(parse_query("https://a.test/x").is_empty());
    }

    #[test]
    fn parse_cookies_reads_the_cookie_and_set_cookie_headers() {
        // The "=" is looked for before trimming, so " =x" gives a pair with an empty name.
        let request = [header("Cookie", "a=1; b = 2; =x; c")];
        assert_eq!(
            parse_cookies(&request, CookieKind::Request),
            vec![header("a", "1"), header("b", "2"), header("", "x")]
        );
        assert!(parse_cookies(&request, CookieKind::Response).is_empty());
        let response = [
            header("Set-Cookie", "sid=abc=; Path=/"),
            header("set-cookie", "x=1"),
        ];
        assert_eq!(
            parse_cookies(&response, CookieKind::Response),
            vec![header("sid", "abc=; Path=/"), header("x", "1")]
        );
    }

    #[test]
    fn parse_form_decodes_the_pairs() {
        assert_eq!(
            parse_form("a=1&b=%C3%A9"),
            vec![header("a", "1"), header("b", "é")]
        );
        assert_eq!(parse_form("?a=1"), vec![header("a", "1")]);
        assert!(parse_form("").is_empty());
    }

    #[test]
    fn body_text_names_a_binary_body() {
        assert_eq!(body_text(None), "");
        let binary = BodyData {
            text: None,
            base64: Some("AAEC".into()),
            size: 2048,
            truncated: false,
        };
        assert_eq!(body_text(Some(&binary)), "<binary data, 2.0 KB>");
        let empty = BodyData {
            text: None,
            base64: None,
            size: 0,
            truncated: false,
        };
        assert_eq!(body_text(Some(&empty)), "");
    }

    #[test]
    fn raw_request_and_response_are_the_messages_as_sent() {
        let flow = detail();
        assert_eq!(
            raw_request(&flow),
            "POST /x?y=1 HTTP/1.1\nHost: a.test\n:authority: a.test\nContent-Length: 7\nContent-Type: text/plain\nX-Note: it's\n\na'b"
        );
        assert_eq!(
            raw_response(&flow),
            "HTTP/1.1 201 Created\nContent-Type: application/json\nContent-Length: 13\nContent-Encoding: gzip\nX-Id: 7\n\n{\"a\":[1,2],\"b\":{}}"
        );
        let mut pending = detail();
        pending.summary.status = None;
        assert_eq!(raw_response(&pending), "");
        let mut bare = detail();
        bare.status_text = Some(String::new());
        assert!(raw_response(&bare).starts_with("HTTP/1.1 201\n"));
    }

    #[test]
    fn to_http_message_is_an_editable_mock_file() {
        assert_eq!(
            to_http_message(&detail()),
            "HTTP/1.1 201 Created\nContent-Type: application/json\nX-Id: 7\n\n{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {}\n}"
        );
        let mut bare = detail();
        bare.summary.status = None;
        bare.status_text = None;
        bare.response_body = None;
        bare.response_headers.clear();
        assert_eq!(to_http_message(&bare), "HTTP/1.1 200 OK\n\n");
    }

    #[test]
    fn to_curl_quotes_and_leaves_out_what_curl_sets() {
        assert_eq!(
            to_curl(&detail()),
            "curl -X POST 'https://a.test/x?y=1' \\\n  -H 'Content-Type: text/plain' \\\n  -H 'X-Note: it'\\''s' \\\n  --data-raw 'a'\\''b' \\\n  --compressed"
        );
        let mut bare = detail();
        bare.request_headers.clear();
        bare.request_body = None;
        assert_eq!(
            to_curl(&bare),
            "curl -X POST 'https://a.test/x?y=1' \\\n  --compressed"
        );
    }

    #[test]
    fn new_id_is_twelve_hex_characters_and_distinct() {
        let (a, b) = (new_id(), new_id());
        assert_eq!(a.len(), 12);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
