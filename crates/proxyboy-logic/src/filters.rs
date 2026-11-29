//! The find row's filters and the URL matcher behind "Test your rule". Ported from
//! `src/lib/filters.ts`.
//!
//! Regular expressions run on the `regex` crate, not on JavaScript's engine: a pattern
//! that uses look-around or back-references does not compile here and so matches nothing,
//! as an incomplete pattern does in the TypeScript.

use std::collections::HashSet;

use proxyboy_core::rules::matcher::MatchMode;
use proxyboy_core::{FlowSummary, SearchScope};
use regex::{Regex, RegexBuilder};

use proxyboy_core::flow::FlowState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProtocolFilter {
    #[default]
    All,
    Http,
    Https,
    Websocket,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeFilter {
    Json,
    Form,
    Xml,
    Js,
    Css,
    Graphql,
    Document,
    Media,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusFilter {
    S1xx,
    S2xx,
    S3xx,
    S4xx,
    S5xx,
}

pub const PROTOCOL_FILTERS: [(ProtocolFilter, &str); 4] = [
    (ProtocolFilter::All, "All"),
    (ProtocolFilter::Http, "HTTP"),
    (ProtocolFilter::Https, "HTTPS"),
    (ProtocolFilter::Websocket, "WebSocket"),
];

pub const TYPE_FILTERS: [(TypeFilter, &str); 9] = [
    (TypeFilter::Json, "JSON"),
    (TypeFilter::Form, "Form"),
    (TypeFilter::Xml, "XML"),
    (TypeFilter::Js, "JS"),
    (TypeFilter::Css, "CSS"),
    (TypeFilter::Graphql, "GraphQL"),
    (TypeFilter::Document, "Document"),
    (TypeFilter::Media, "Media"),
    (TypeFilter::Other, "Other"),
];

pub const STATUS_FILTERS: [StatusFilter; 5] = [
    StatusFilter::S1xx,
    StatusFilter::S2xx,
    StatusFilter::S3xx,
    StatusFilter::S4xx,
    StatusFilter::S5xx,
];

impl ProtocolFilter {
    pub fn id(self) -> &'static str {
        match self {
            ProtocolFilter::All => "all",
            ProtocolFilter::Http => "http",
            ProtocolFilter::Https => "https",
            ProtocolFilter::Websocket => "websocket",
        }
    }
}

impl TypeFilter {
    pub fn id(self) -> &'static str {
        match self {
            TypeFilter::Json => "json",
            TypeFilter::Form => "form",
            TypeFilter::Xml => "xml",
            TypeFilter::Js => "js",
            TypeFilter::Css => "css",
            TypeFilter::Graphql => "graphql",
            TypeFilter::Document => "document",
            TypeFilter::Media => "media",
            TypeFilter::Other => "other",
        }
    }
}

impl StatusFilter {
    pub fn id(self) -> &'static str {
        match self {
            StatusFilter::S1xx => "1xx",
            StatusFilter::S2xx => "2xx",
            StatusFilter::S3xx => "3xx",
            StatusFilter::S4xx => "4xx",
            StatusFilter::S5xx => "5xx",
        }
    }

    /// The hundreds digit the filter stands for (`Number(s[0])`).
    pub fn class(self) -> u16 {
        match self {
            StatusFilter::S1xx => 1,
            StatusFilter::S2xx => 2,
            StatusFilter::S3xx => 3,
            StatusFilter::S4xx => 4,
            StatusFilter::S5xx => 5,
        }
    }
}

/// What the text filter looks at: the flow table's own columns (`QuickField`), or the
/// full-text search of headers and bodies, which the engine runs (`SearchScope`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextField {
    Url,
    Host,
    Path,
    Method,
    Status,
    Client,
    Any,
    RequestHeader,
    ResponseHeader,
    RequestBody,
    ResponseBody,
}

impl TextField {
    pub fn id(self) -> &'static str {
        match self {
            TextField::Url => "url",
            TextField::Host => "host",
            TextField::Path => "path",
            TextField::Method => "method",
            TextField::Status => "status",
            TextField::Client => "client",
            TextField::Any => "any",
            TextField::RequestHeader => "requestHeader",
            TextField::ResponseHeader => "responseHeader",
            TextField::RequestBody => "requestBody",
            TextField::ResponseBody => "responseBody",
        }
    }

    /// The engine's scope for a deep field, None for a field of the table (`isDeepField`).
    pub fn deep(self) -> Option<SearchScope> {
        match self {
            TextField::Any => Some(SearchScope::Any),
            TextField::RequestHeader => Some(SearchScope::RequestHeader),
            TextField::ResponseHeader => Some(SearchScope::ResponseHeader),
            TextField::RequestBody => Some(SearchScope::RequestBody),
            TextField::ResponseBody => Some(SearchScope::ResponseBody),
            _ => None,
        }
    }
}

pub fn is_deep_field(field: TextField) -> bool {
    field.deep().is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOp {
    Contains,
    NotContains,
    Equals,
    StartsWith,
    EndsWith,
    Regex,
}

impl TextOp {
    pub fn id(self) -> &'static str {
        match self {
            TextOp::Contains => "contains",
            TextOp::NotContains => "notContains",
            TextOp::Equals => "equals",
            TextOp::StartsWith => "startsWith",
            TextOp::EndsWith => "endsWith",
            TextOp::Regex => "regex",
        }
    }
}

pub const TEXT_FIELDS: [(TextField, &str); 6] = [
    (TextField::Url, "URL"),
    (TextField::Host, "Host"),
    (TextField::Path, "Path"),
    (TextField::Method, "Method"),
    (TextField::Status, "Status"),
    (TextField::Client, "Client"),
];

/// Shown as a second group in the field menu.
pub const DEEP_TEXT_FIELDS: [(TextField, &str); 5] = [
    (TextField::Any, "Anywhere"),
    (TextField::RequestHeader, "Request header"),
    (TextField::ResponseHeader, "Response header"),
    (TextField::RequestBody, "Request body"),
    (TextField::ResponseBody, "Response body"),
];

pub const TEXT_OPS: [(TextOp, &str); 6] = [
    (TextOp::Contains, "Contains"),
    (TextOp::NotContains, "Not contains"),
    (TextOp::Equals, "Equals"),
    (TextOp::StartsWith, "Starts with"),
    (TextOp::EndsWith, "Ends with"),
    (TextOp::Regex, "Regex"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFilter {
    pub enabled: bool,
    pub field: TextField,
    pub op: TextOp,
    pub text: String,
}

/// Sources column selection: narrows the table to a client and/or host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub client: Option<String>,
    pub host: Option<String>,
    pub pinned_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterState {
    pub protocol: ProtocolFilter,
    pub types: Vec<TypeFilter>,
    pub statuses: Vec<StatusFilter>,
    pub text: TextFilter,
    pub scope: Scope,
}

pub const EMPTY_SCOPE: Scope = Scope {
    client: None,
    host: None,
    pinned_only: false,
};

/// `/\/graphql\b/.test(path)`.
fn has_graphql_segment(path: &str) -> bool {
    path.match_indices("/graphql").any(|(at, word)| {
        path[at + word.len()..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
    })
}

fn type_of(path: &str, response: Option<&str>, request: Option<&str>) -> TypeFilter {
    let res = response.unwrap_or("").to_lowercase();
    let req = request.unwrap_or("").to_lowercase();
    if has_graphql_segment(path) {
        return TypeFilter::Graphql;
    }
    if res.contains("json") {
        return TypeFilter::Json;
    }
    if res.contains("html") {
        return TypeFilter::Document;
    }
    if res.contains("xml") {
        return TypeFilter::Xml;
    }
    if res.contains("javascript") || res.contains("ecmascript") {
        return TypeFilter::Js;
    }
    if res.contains("css") {
        return TypeFilter::Css;
    }
    if ["image/", "video/", "audio/", "font/"]
        .iter()
        .any(|p| res.starts_with(p))
    {
        return TypeFilter::Media;
    }
    if req.contains("x-www-form-urlencoded") || req.contains("multipart/form-data") {
        return TypeFilter::Form;
    }
    TypeFilter::Other
}

pub fn flow_type(flow: &FlowSummary) -> TypeFilter {
    type_of(
        &flow.path,
        flow.response_content_type.as_deref(),
        flow.request_content_type.as_deref(),
    )
}

/// Media and font subtypes that are better known by a shorter name.
fn short_subtype(subtype: &str) -> Option<&'static str> {
    Some(match subtype {
        "jpeg" => "jpg",
        "svg+xml" => "svg",
        "x-icon" => "ico",
        "vnd.microsoft.icon" => "ico",
        "mpeg" => "mp3",
        "quicktime" => "mov",
        _ => return None,
    })
}

/// What a flow answered with, in a word for the TYPE column: json, html, js, webp, none.
/// The same grouping as `flow_type`, but naming the format where the group is wide.
pub fn short_type(flow: &FlowSummary) -> String {
    if flow.is_websocket {
        return "ws".into();
    }
    if flow.state != FlowState::Completed {
        return String::new();
    }
    let content_type = flow.response_content_type.as_deref().unwrap_or("");
    let kind = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if kind.is_empty() {
        return "none".into();
    }
    // `type.slice(type.indexOf('/') + 1)`: without a slash that is the whole string.
    let subtype = kind.find('/').map_or(kind.as_str(), |i| &kind[i + 1..]);
    match type_of("", flow.response_content_type.as_deref(), None) {
        TypeFilter::Json => return "json".into(),
        TypeFilter::Document => return "html".into(),
        TypeFilter::Xml => {
            return if kind.starts_with("image/") {
                "svg".into()
            } else {
                "xml".into()
            }
        }
        TypeFilter::Js => return "js".into(),
        TypeFilter::Css => return "css".into(),
        TypeFilter::Media => {
            return short_subtype(subtype)
                .map(str::to_string)
                .unwrap_or_else(|| subtype.strip_prefix("x-").unwrap_or(subtype).to_string())
        }
        _ => {}
    }
    if kind.contains("x-www-form-urlencoded") || kind.starts_with("multipart/") {
        return "form".into();
    }
    if kind == "text/plain" {
        return "text".into();
    }
    if kind == "application/octet-stream" {
        return "bin".into();
    }
    // "application/x-protobuf" reads as protobuf, "application/vnd.mapbox-vector-tile" as
    // its last word.
    let bare = subtype
        .strip_prefix("x-")
        .or_else(|| subtype.strip_prefix("vnd."))
        .unwrap_or(subtype);
    let last = bare.rsplit(['.', '+', '-']).next().unwrap_or("");
    if last.is_empty() { subtype } else { last }.to_string()
}

fn field_value(flow: &FlowSummary, field: TextField) -> String {
    match field {
        TextField::Url => flow.url.clone(),
        TextField::Host => flow.host.clone(),
        TextField::Path => flow.path.clone(),
        TextField::Method => flow.method.clone(),
        TextField::Status => flow.status.map(|s| s.to_string()).unwrap_or_default(),
        TextField::Client => flow.client.clone(),
        // Deep fields are answered by the engine, never read from the row.
        _ => String::new(),
    }
}

pub type Predicate<'a> = Box<dyn Fn(&FlowSummary) -> bool + 'a>;

/// Builds a predicate once per filter change so the per-row check stays cheap.
///
/// `deep_matches` is the result of the engine's full-text search for the current text
/// filter; None while it has not answered.
pub fn build_predicate<'a>(
    filter: &'a FilterState,
    pinned_hosts: &'a HashSet<String>,
    deep_matches: Option<&'a HashSet<u64>>,
) -> Predicate<'a> {
    let mut checks: Vec<Predicate<'a>> = Vec::new();
    let FilterState {
        scope,
        protocol,
        types,
        statuses,
        text,
    } = filter;

    if scope.pinned_only {
        checks.push(Box::new(move |f| pinned_hosts.contains(&f.host)));
    }
    if let Some(client) = &scope.client {
        checks.push(Box::new(move |f| &f.client == client));
    }
    if let Some(host) = &scope.host {
        checks.push(Box::new(move |f| &f.host == host));
    }

    match protocol {
        ProtocolFilter::Websocket => checks.push(Box::new(|f| f.is_websocket)),
        ProtocolFilter::All => {}
        other => {
            let scheme = other.id();
            checks.push(Box::new(move |f| f.scheme == scheme));
        }
    }

    if !types.is_empty() {
        checks.push(Box::new(move |f| types.contains(&flow_type(f))));
    }
    if !statuses.is_empty() {
        checks.push(Box::new(move |f| {
            f.status
                .is_some_and(|s| statuses.iter().any(|st| st.class() == s / 100))
        }));
    }

    let field = text.field;
    if text.enabled && !text.text.trim().is_empty() {
        if is_deep_field(field) {
            // Bodies and headers are not in the list data: the engine searched them and
            // gave back ids.
            let wanted = text.op != TextOp::NotContains;
            checks.push(Box::new(move |f| {
                deep_matches.is_some_and(|m| m.contains(&f.id)) == wanted
            }));
        } else {
            let trimmed = text.text.trim();
            let needle = trimmed.to_lowercase();
            let op = text.op;
            let mut regex: Option<Regex> = None;
            if op == TextOp::Regex {
                match RegexBuilder::new(trimmed).case_insensitive(true).build() {
                    Ok(r) => regex = Some(r),
                    // An incomplete pattern while typing matches nothing instead of
                    // failing.
                    Err(_) => checks.push(Box::new(|_| false)),
                }
            }
            checks.push(Box::new(move |f| {
                let value = field_value(f, field).to_lowercase();
                match op {
                    TextOp::Contains => value.contains(&needle),
                    TextOp::NotContains => !value.contains(&needle),
                    TextOp::Equals => value == needle,
                    TextOp::StartsWith => value.starts_with(&needle),
                    TextOp::EndsWith => value.ends_with(&needle),
                    TextOp::Regex => regex
                        .as_ref()
                        .is_some_and(|r| r.is_match(&field_value(f, field))),
                }
            }));
        }
    }

    Box::new(move |flow| checks.iter().all(|check| check(flow)))
}

/// Mirrors crates/proxyboy-core/src/rules/matcher.rs so "Test your rule" agrees with the
/// engine.
pub fn matches_url(pattern: &str, mode: MatchMode, include_subpaths: bool, url: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    match mode {
        MatchMode::Regex => Regex::new(pattern).is_ok_and(|r| r.is_match(url)),
        MatchMode::Exact => {
            if url == pattern {
                return true;
            }
            if !include_subpaths {
                return false;
            }
            if pattern.ends_with('/') {
                url.starts_with(pattern)
            } else {
                url.starts_with(&format!("{pattern}/"))
            }
        }
        MatchMode::Wildcard => {
            // A pattern without a scheme ("api.example.com/v1/*") applies to both http
            // and https.
            let full = if pattern.contains("://") {
                pattern.to_string()
            } else {
                format!("*://{pattern}")
            };
            let mut escaped = String::new();
            for c in full.chars() {
                match c {
                    '.' | '+' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
                        escaped.push('\\');
                        escaped.push(c);
                    }
                    '*' => escaped.push_str(".*"),
                    '?' => escaped.push('.'),
                    _ => escaped.push(c),
                }
            }
            let tail = if include_subpaths { "(/.*)?" } else { "" };
            Regex::new(&format!("^{escaped}{tail}$")).is_ok_and(|r| r.is_match(url))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::flow::FlowSource;

    fn flow() -> FlowSummary {
        FlowSummary {
            id: 1,
            method: "GET".into(),
            url: "https://a.test/x".into(),
            scheme: "https".into(),
            host: "a.test".into(),
            path: "/x".into(),
            client: "test".into(),
            client_addr: "127.0.0.1".into(),
            status: Some(200),
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: Some(1),
            request_size: 0,
            response_size: Some(0),
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: vec![],
            is_websocket: false,
            error: None,
        }
    }

    fn with_response(content_type: Option<&str>) -> FlowSummary {
        FlowSummary {
            response_content_type: content_type.map(str::to_string),
            ..flow()
        }
    }

    fn wildcard(p: &str, sub: bool, url: &str) -> bool {
        matches_url(p, MatchMode::Wildcard, sub, url)
    }

    #[test]
    fn matches_url_lets_scheme_wildcard_match_http_and_https_and_nothing_else() {
        let p = "*://api.example.com/v1/*";
        assert!(wildcard(p, false, "https://api.example.com/v1/users"));
        assert!(wildcard(p, false, "http://api.example.com/v1/users"));
        assert!(!wildcard(p, false, "https://other.example.com/v1/users"));
        assert!(!wildcard(p, false, "https://api.example.com/v2/x"));
    }

    #[test]
    fn matches_url_gives_the_same_answers_when_the_pattern_is_written_without_a_scheme() {
        let p = "api.example.com/v1/*";
        assert!(wildcard(p, false, "https://api.example.com/v1/users"));
        assert!(wildcard(p, false, "http://api.example.com/v1/users"));
        assert!(!wildcard(p, false, "https://other.example.com/v1/users"));
        assert!(!wildcard(p, false, "https://api.example.com/v2/x"));
    }

    #[test]
    fn matches_url_extends_to_subpaths_but_not_to_a_longer_sibling_name() {
        let p = "*://api.example.com/v1";
        assert!(wildcard(p, true, "https://api.example.com/v1"));
        assert!(wildcard(p, true, "http://api.example.com/v1/users"));
        assert!(!wildcard(p, true, "https://api.example.com/v10"));
    }

    #[test]
    fn matches_url_matches_nothing_for_an_empty_pattern() {
        assert!(!wildcard("", false, "https://a.test/"));
    }

    #[test]
    fn flow_type_groups_by_response_content_type() {
        assert_eq!(
            flow_type(&with_response(Some("application/json; charset=utf-8"))),
            TypeFilter::Json
        );
        assert_eq!(
            flow_type(&with_response(Some("text/html"))),
            TypeFilter::Document
        );
        assert_eq!(
            flow_type(&with_response(Some("image/webp"))),
            TypeFilter::Media
        );
        assert_eq!(flow_type(&with_response(None)), TypeFilter::Other);
    }

    #[test]
    fn short_type_names_json_html_js_and_css() {
        let st = |ct| short_type(&with_response(Some(ct)));
        assert_eq!(st("application/json; charset=utf-8"), "json");
        assert_eq!(st("text/html; charset=utf-8"), "html");
        assert_eq!(st("application/javascript"), "js");
        assert_eq!(st("text/css"), "css");
    }

    #[test]
    fn short_type_names_the_format_of_an_image() {
        let st = |ct| short_type(&with_response(Some(ct)));
        assert_eq!(st("image/webp"), "webp");
        assert_eq!(st("image/svg+xml"), "svg");
        assert_eq!(st("image/jpeg"), "jpg");
    }

    #[test]
    fn short_type_says_none_for_a_completed_flow_without_a_content_type() {
        assert_eq!(short_type(&with_response(None)), "none");
    }

    #[test]
    fn short_type_is_empty_while_the_flow_is_pending() {
        let pending = FlowSummary {
            state: FlowState::Pending,
            ..with_response(None)
        };
        assert_eq!(short_type(&pending), "");
    }

    #[test]
    fn short_type_says_ws_for_a_websocket_flow() {
        let ws = FlowSummary {
            is_websocket: true,
            ..with_response(None)
        };
        assert_eq!(short_type(&ws), "ws");
    }

    // Beyond filters.test.ts: the paths its comments describe.

    #[test]
    fn short_type_names_other_formats_by_their_last_word() {
        let st = |ct| short_type(&with_response(Some(ct)));
        assert_eq!(st("application/x-protobuf"), "protobuf");
        assert_eq!(st("application/vnd.mapbox-vector-tile"), "tile");
        assert_eq!(st("application/octet-stream"), "bin");
        assert_eq!(st("text/plain"), "text");
        assert_eq!(st("application/x-www-form-urlencoded"), "form");
        assert_eq!(st("application/ld+json"), "json");
    }

    #[test]
    fn predicate_filters_by_text_and_scope() {
        let mut state = FilterState {
            protocol: ProtocolFilter::All,
            types: vec![],
            statuses: vec![],
            text: TextFilter {
                enabled: true,
                field: TextField::Host,
                op: TextOp::Contains,
                text: " A.TE ".into(),
            },
            scope: EMPTY_SCOPE,
        };
        let pinned = HashSet::new();
        assert!(build_predicate(&state, &pinned, None)(&flow()));
        state.text.op = TextOp::NotContains;
        assert!(!build_predicate(&state, &pinned, None)(&flow()));
        state.text.op = TextOp::Regex;
        state.text.text = "(".into();
        assert!(!build_predicate(&state, &pinned, None)(&flow()));
        state.text.text = "^A\\.TEST$".into();
        assert!(build_predicate(&state, &pinned, None)(&flow()));
        state.text.enabled = false;
        state.statuses = vec![StatusFilter::S4xx];
        assert!(!build_predicate(&state, &pinned, None)(&flow()));
        state.statuses = vec![StatusFilter::S2xx];
        assert!(build_predicate(&state, &pinned, None)(&flow()));
    }

    #[test]
    fn predicate_uses_the_engines_ids_for_deep_fields() {
        let state = FilterState {
            protocol: ProtocolFilter::Https,
            types: vec![],
            statuses: vec![],
            text: TextFilter {
                enabled: true,
                field: TextField::ResponseBody,
                op: TextOp::Contains,
                text: "x".into(),
            },
            scope: EMPTY_SCOPE,
        };
        let pinned = HashSet::new();
        let ids: HashSet<u64> = [1].into();
        assert!(!build_predicate(&state, &pinned, None)(&flow()));
        assert!(build_predicate(&state, &pinned, Some(&ids))(&flow()));
    }
}
