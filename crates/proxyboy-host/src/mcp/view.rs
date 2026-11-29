//! How captured traffic is shown to an agent: filtered, compact, and with bodies in pages
//! so one large response cannot fill the agent's context.

use proxyboy_core::flow::{BodyData, FlowDetail, FlowState, FlowSummary, FlowTag};
use proxyboy_core::{TraceLevel, TraceLine};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// One of the four kinds of rule: a mock, a redirect, a script or an exposed port (expose).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleKind {
    Mock,
    Redirect,
    Expose,
    Script,
}

impl RuleKind {
    fn tag(self) -> FlowTag {
        match self {
            Self::Mock => FlowTag::Mock,
            Self::Redirect => FlowTag::Redirect,
            Self::Expose => FlowTag::Expose,
            Self::Script => FlowTag::Script,
        }
    }
}

/// Which captured flows to return. All given conditions must hold.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct FlowFilter {
    /// Only flows whose host contains this text (case-insensitive).
    pub host: Option<String>,
    /// Only flows whose full URL contains this text (case-insensitive).
    pub url_contains: Option<String>,
    /// Only this HTTP method, for example "POST".
    pub method: Option<String>,
    /// Only flows from this client: the IP address of a phone or another machine
    /// ("192.168.1.44"), or the name of a program on this Mac ("curl"). Case-insensitive.
    pub client: Option<String>,
    /// A status code ("404"), a class ("2xx" to "5xx"), "failed" (no response: connection
    /// or TLS error) or "pending" (still waiting for the response).
    pub status: Option<String>,
    /// Only flows that a rule of this kind acted on.
    pub tag: Option<RuleKind>,
    /// Only flows with an id above this one, i.e. captured after it.
    pub after_id: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusFilter {
    Code(u16),
    /// The first digit: 2 for "2xx".
    Class(u16),
    Failed,
    Pending,
}

/// A [`FlowFilter`] checked and ready to apply.
#[derive(Clone, Debug)]
pub struct Matching {
    host: Option<String>,
    url: Option<String>,
    method: Option<String>,
    client: Option<String>,
    status: Option<StatusFilter>,
    tag: Option<FlowTag>,
    after_id: u64,
}

fn lowered(text: &Option<String>) -> Option<String> {
    text.as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
}

impl FlowFilter {
    pub fn compile(&self) -> Result<Matching, String> {
        let status = match lowered(&self.status) {
            None => None,
            Some(text) => Some(match text.as_str() {
                "failed" | "error" => StatusFilter::Failed,
                "pending" => StatusFilter::Pending,
                class if class.len() == 3 && class.ends_with("xx") => match class.as_bytes()[0] {
                    digit @ b'1'..=b'5' => StatusFilter::Class(u16::from(digit - b'0')),
                    _ => return Err(format!("Unknown status class \"{text}\": use 1xx to 5xx")),
                },
                code => StatusFilter::Code(code.parse().map_err(|_| format!("Unknown status \"{text}\": use a code like 404, a class like 4xx, \"failed\" or \"pending\""))?),
            }),
        };
        Ok(Matching {
            host: lowered(&self.host),
            url: lowered(&self.url_contains),
            method: lowered(&self.method),
            client: lowered(&self.client),
            status,
            tag: self.tag.map(RuleKind::tag),
            after_id: self.after_id.unwrap_or(0),
        })
    }
}

impl Matching {
    pub fn after_id(&self) -> u64 {
        self.after_id
    }

    pub fn set_after_id(&mut self, id: u64) {
        self.after_id = id;
    }

    pub fn accepts(&self, flow: &FlowSummary) -> bool {
        if flow.id <= self.after_id {
            return false;
        }
        if self
            .host
            .as_ref()
            .is_some_and(|host| !flow.host.to_lowercase().contains(host))
        {
            return false;
        }
        if self
            .url
            .as_ref()
            .is_some_and(|url| !flow.url.to_lowercase().contains(url))
        {
            return false;
        }
        if self
            .method
            .as_ref()
            .is_some_and(|method| !flow.method.eq_ignore_ascii_case(method))
        {
            return false;
        }
        // The name shown for the client, or the address it connected from, whatever its port.
        if self.client.as_ref().is_some_and(|client| {
            flow.client.to_lowercase() != *client
                && flow.client_addr.rsplit_once(':').map(|(ip, _port)| ip) != Some(client.as_str())
        }) {
            return false;
        }
        if self.tag.is_some_and(|tag| !flow.tags.contains(&tag)) {
            return false;
        }
        match self.status {
            None => true,
            Some(StatusFilter::Failed) => flow.state == FlowState::Failed,
            Some(StatusFilter::Pending) => flow.state == FlowState::Pending,
            Some(StatusFilter::Code(code)) => flow.status == Some(code),
            Some(StatusFilter::Class(class)) => {
                flow.status.is_some_and(|status| status / 100 == class)
            }
        }
    }
}

/// One request in a list: enough to pick the interesting ones, without headers or bodies.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowRow<'a> {
    id: u64,
    method: &'a str,
    url: &'a str,
    status: Option<u16>,
    state: FlowState,
    /// Epoch milliseconds.
    started_at: u64,
    duration_ms: Option<u64>,
    request_size: u64,
    response_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_content_type: Option<&'a str>,
    client: &'a str,
    #[serde(skip_serializing_if = "<[FlowTag]>::is_empty")]
    tags: &'a [FlowTag],
    /// The rule behind each tag, in the same order; `get_rules` lists them by id.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    rule_ids: &'a [String],
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_websocket: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a str>,
}

impl<'a> From<&'a FlowSummary> for FlowRow<'a> {
    fn from(flow: &'a FlowSummary) -> Self {
        Self {
            id: flow.id,
            method: &flow.method,
            url: &flow.url,
            status: flow.status,
            state: flow.state,
            started_at: flow.started_at,
            duration_ms: flow.duration_ms,
            request_size: flow.request_size,
            response_size: flow.response_size,
            response_content_type: flow.response_content_type.as_deref(),
            client: &flow.client,
            tags: &flow.tags,
            rule_ids: &flow.rule_ids,
            is_websocket: flow.is_websocket,
            error: flow.error.as_deref(),
        }
    }
}

pub fn rows(flows: &[FlowSummary]) -> Vec<FlowRow<'_>> {
    flows.iter().map(FlowRow::from).collect()
}

/// The newest `limit` flows the filter accepts, newest first, and how many it accepted in all.
/// `flows` is oldest first, as the store returns it.
pub fn newest_matching<'a>(
    flows: &'a [FlowSummary],
    matching: &Matching,
    limit: usize,
) -> (Vec<&'a FlowSummary>, usize) {
    let mut matched = 0;
    let mut picked = Vec::new();
    for flow in flows.iter().rev().filter(|flow| matching.accepts(flow)) {
        matched += 1;
        if picked.len() < limit {
            picked.push(flow);
        }
    }
    (picked, matched)
}

/// Which trace lines to return. All given conditions must hold.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TraceLineFilter {
    /// Only trace lines with an id above this one, i.e. sent after it.
    pub after_id: Option<u64>,
    /// Only trace lines at least this serious: "debug", "info", "warn" or "error".
    pub level: Option<String>,
    /// Only trace lines with this tag (case-insensitive).
    pub tag: Option<String>,
    /// Only trace lines whose message or data contains this text (case-insensitive).
    pub contains: Option<String>,
}

/// A [`TraceLineFilter`] checked and ready to apply.
#[derive(Clone, Debug)]
pub struct TraceLineMatching {
    after_id: u64,
    level: TraceLevel,
    tag: Option<String>,
    contains: Option<String>,
}

impl TraceLineFilter {
    pub fn compile(&self) -> Result<TraceLineMatching, String> {
        let level = match lowered(&self.level).as_deref() {
            None | Some("debug") => TraceLevel::Debug,
            Some("info") => TraceLevel::Info,
            Some("warn") => TraceLevel::Warn,
            Some("error") => TraceLevel::Error,
            Some(other) => {
                return Err(format!(
                    "Unknown level \"{other}\": use debug, info, warn or error"
                ))
            }
        };
        Ok(TraceLineMatching {
            after_id: self.after_id.unwrap_or(0),
            level,
            tag: lowered(&self.tag),
            contains: lowered(&self.contains),
        })
    }
}

impl TraceLineMatching {
    pub fn accepts(&self, line: &TraceLine) -> bool {
        if line.id <= self.after_id || line.level < self.level {
            return false;
        }
        if self.tag.as_ref().is_some_and(|tag| {
            !line
                .tag
                .as_ref()
                .is_some_and(|own| own.to_lowercase() == *tag)
        }) {
            return false;
        }
        self.contains.as_ref().is_none_or(|text| {
            line.message.to_lowercase().contains(text)
                || line
                    .data
                    .as_ref()
                    .is_some_and(|data| data.to_string().to_lowercase().contains(text))
        })
    }
}

/// One trace line an app sent.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceLineRow<'a> {
    id: u64,
    /// Epoch milliseconds.
    time: u64,
    level: TraceLevel,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<&'a str>,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<&'a Value>,
    client: &'a str,
}

impl<'a> From<&'a TraceLine> for TraceLineRow<'a> {
    fn from(line: &'a TraceLine) -> Self {
        Self {
            id: line.id,
            time: line.time,
            level: line.level,
            tag: line.tag.as_deref(),
            message: &line.message,
            data: line.data.as_ref(),
            client: &line.client,
        }
    }
}

/// A trace line or a flow, in a list that holds both. `kind` is "line" or "flow".
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TraceRow<'a> {
    Line(TraceLineRow<'a>),
    Flow(FlowRow<'a>),
}

impl TraceRow<'_> {
    pub fn id(&self) -> u64 {
        match self {
            Self::Line(line) => line.id,
            Self::Flow(flow) => flow.id,
        }
    }
}

/// The newest `limit` items of `items` (which is oldest first), still oldest first, and
/// how many older ones were left out.
pub fn newest<T>(mut items: Vec<T>, limit: usize) -> (Vec<T>, usize) {
    let skipped = items.len().saturating_sub(limit);
    items.drain(..skipped);
    (items, skipped)
}

/// Trace lines and flows with an id above `after_id`, in the order they happened.
/// Ids come from one sequence, so sorting by id is sorting by arrival.
pub fn trace<'a>(
    flows: &'a [FlowSummary],
    lines: &'a [TraceLine],
    after_id: u64,
) -> Vec<TraceRow<'a>> {
    let mut rows: Vec<TraceRow<'a>> = flows
        .iter()
        .filter(|flow| flow.id > after_id)
        .map(|flow| TraceRow::Flow(flow.into()))
        .chain(
            lines
                .iter()
                .filter(|line| line.id > after_id)
                .map(|line| TraceRow::Line(line.into())),
        )
        .collect();
    rows.sort_by_key(TraceRow::id);
    rows
}

/// Part of a body's text, counted in characters so a page never splits one.
pub fn body_page(body: &BodyData, offset: usize, max_chars: usize) -> Value {
    let mut page = json!({ "size": body.size });
    if body.truncated {
        // The capture limit, not this page: the rest was never stored.
        page["captureTruncated"] = json!(true);
    }
    match &body.text {
        Some(text) => {
            let total = text.chars().count();
            let shown: String = text.chars().skip(offset).take(max_chars).collect();
            let end = offset.min(total) + shown.chars().count();
            page["text"] = json!(shown);
            if offset > 0 || end < total {
                page["offset"] = json!(offset.min(total));
                page["totalChars"] = json!(total);
                page["hasMore"] = json!(end < total);
            }
        }
        // Not text (an image, protobuf, ...): the bytes would only be noise.
        None => page["binary"] = json!(true),
    }
    page
}

/// One request in full. Bodies are decoded (decompressed) text, cut to a page.
pub fn detail(flow: &FlowDetail, with_bodies: bool, offset: usize, max_chars: usize) -> Value {
    let mut out = serde_json::to_value(FlowRow::from(&flow.summary)).unwrap_or_else(|_| json!({}));
    out["httpVersion"] = json!(flow.summary.http_version);
    out["clientAddr"] = json!(flow.summary.client_addr);
    if let Some(text) = &flow.status_text {
        out["statusText"] = json!(text);
    }
    if let Some(url) = &flow.upstream_url {
        // A rule sent the request somewhere else than the URL says.
        out["upstreamUrl"] = json!(url);
    }
    if let Some(url) = &flow.requested_url {
        out["requestedUrl"] = json!(url);
    }
    out["requestHeaders"] = json!(flow.request_headers);
    out["responseHeaders"] = json!(flow.response_headers);
    if with_bodies {
        if let Some(body) = &flow.request_body {
            out["requestBody"] = body_page(body, offset, max_chars);
        }
        if let Some(body) = &flow.response_body {
            out["responseBody"] = body_page(body, offset, max_chars);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::flow::FlowSource;

    fn flow(id: u64, method: &str, url: &str, status: Option<u16>) -> FlowSummary {
        let host = url
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or_default()
            .to_string();
        FlowSummary {
            id,
            method: method.into(),
            url: url.into(),
            scheme: "https".into(),
            host,
            path: "/".into(),
            client: "curl".into(),
            client_addr: "127.0.0.1:5000".into(),
            status,
            state: if status.is_some() {
                FlowState::Completed
            } else {
                FlowState::Pending
            },
            started_at: 1_000 + id,
            duration_ms: status.map(|_| 12),
            request_size: 0,
            response_size: status.map(|_| 2),
            request_content_type: None,
            response_content_type: Some("application/json".into()),
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: Vec::new(),
            rule_ids: Vec::new(),
            is_websocket: false,
            error: None,
        }
    }

    fn filter(change: impl FnOnce(&mut FlowFilter)) -> Matching {
        let mut filter = FlowFilter::default();
        change(&mut filter);
        filter.compile().unwrap()
    }

    #[test]
    fn filters_combine_and_ignore_case() {
        let get = flow(1, "GET", "https://API.example.com/users", Some(200));
        let post = flow(2, "POST", "https://api.example.com/login", Some(401));

        assert!(filter(|f| f.host = Some("api.EXAMPLE".into())).accepts(&get));
        assert!(!filter(|f| f.host = Some("other.com".into())).accepts(&get));
        assert!(filter(|f| f.url_contains = Some("/LOGIN".into())).accepts(&post));
        assert!(!filter(|f| f.method = Some("post".into())).accepts(&get));
        let both = filter(|f| {
            f.method = Some("post".into());
            f.host = Some("example".into());
        });
        assert!(both.accepts(&post) && !both.accepts(&get));
        // Blank text is no condition at all.
        assert!(filter(|f| f.host = Some("  ".into())).accepts(&get));
    }

    #[test]
    fn requests_can_be_picked_by_the_client_that_sent_them() {
        let local = flow(1, "GET", "https://a.test/", Some(200));
        let mut phone = flow(2, "GET", "https://a.test/", Some(200));
        phone.client = "192.168.1.44".into();
        phone.client_addr = "192.168.1.44:50123".into();

        let from_phone = filter(|f| f.client = Some("192.168.1.44".into()));
        assert!(from_phone.accepts(&phone) && !from_phone.accepts(&local));
        // A program on this Mac goes by its name, or by the address every one of them has.
        assert!(filter(|f| f.client = Some("CURL".into())).accepts(&local));
        assert!(filter(|f| f.client = Some("127.0.0.1".into())).accepts(&local));
        // Part of an address is not that address.
        assert!(!filter(|f| f.client = Some("192.168.1.4".into())).accepts(&phone));
    }

    #[test]
    fn status_is_a_code_a_class_or_a_state() {
        let ok = flow(1, "GET", "https://a.test/", Some(204));
        let missing = flow(2, "GET", "https://a.test/", Some(404));
        let waiting = flow(3, "GET", "https://a.test/", None);
        let mut failed = flow(4, "GET", "https://a.test/", None);
        failed.state = FlowState::Failed;

        assert!(filter(|f| f.status = Some("404".into())).accepts(&missing));
        assert!(!filter(|f| f.status = Some("404".into())).accepts(&ok));
        assert!(filter(|f| f.status = Some("2XX".into())).accepts(&ok));
        assert!(!filter(|f| f.status = Some("4xx".into())).accepts(&waiting));
        assert!(filter(|f| f.status = Some("pending".into())).accepts(&waiting));
        assert!(filter(|f| f.status = Some("failed".into())).accepts(&failed));
        assert!(!filter(|f| f.status = Some("failed".into())).accepts(&waiting));

        for wrong in ["9xx", "abc", "20x"] {
            assert!(
                FlowFilter {
                    status: Some(wrong.into()),
                    ..Default::default()
                }
                .compile()
                .is_err(),
                "{wrong}"
            );
        }
    }

    #[test]
    fn tags_and_after_id_narrow_the_list() {
        let mut mapped = flow(5, "GET", "https://a.test/", Some(200));
        mapped.tags = vec![FlowTag::Mock];
        let plain = flow(6, "GET", "https://a.test/", Some(200));

        assert!(filter(|f| f.tag = Some(RuleKind::Mock)).accepts(&mapped));
        assert!(!filter(|f| f.tag = Some(RuleKind::Mock)).accepts(&plain));
        assert!(!filter(|f| f.tag = Some(RuleKind::Script)).accepts(&mapped));
        let after = filter(|f| f.after_id = Some(5));
        assert!(!after.accepts(&mapped) && after.accepts(&plain));
    }

    #[test]
    fn the_newest_come_first_and_the_total_is_counted_past_the_limit() {
        let flows: Vec<_> = (1..=5)
            .map(|id| flow(id, "GET", "https://a.test/", Some(200)))
            .collect();
        let (picked, matched) = newest_matching(&flows, &filter(|_| {}), 2);
        assert_eq!(picked.iter().map(|f| f.id).collect::<Vec<_>>(), [5, 4]);
        assert_eq!(matched, 5);
    }

    #[test]
    fn rows_leave_out_what_is_empty() {
        let plain = flow(1, "GET", "https://a.test/", Some(200));
        let row = serde_json::to_value(FlowRow::from(&plain)).unwrap();
        assert_eq!(row["id"], 1);
        assert_eq!(row["state"], "completed");
        assert!(
            row.get("tags").is_none()
                && row.get("ruleIds").is_none()
                && row.get("error").is_none()
                && row.get("isWebsocket").is_none()
        );

        let mut tagged = flow(2, "GET", "https://a.test/", None);
        tagged.tags = vec![FlowTag::Script];
        tagged.rule_ids = vec!["flags".into()];
        tagged.error = Some("connection refused".into());
        let row = serde_json::to_value(FlowRow::from(&tagged)).unwrap();
        assert_eq!(row["tags"], json!(["script"]));
        assert_eq!(row["ruleIds"], json!(["flags"]));
        assert_eq!(row["error"], "connection refused");
    }

    fn text_body(text: &str) -> BodyData {
        BodyData {
            text: Some(text.into()),
            base64: None,
            size: text.len() as u64,
            truncated: false,
        }
    }

    #[test]
    fn a_short_body_is_returned_whole_without_paging_fields() {
        let page = body_page(&text_body("{\"a\":1}"), 0, 100);
        assert_eq!(page["text"], "{\"a\":1}");
        assert!(page.get("hasMore").is_none() && page.get("totalChars").is_none());
    }

    #[test]
    fn a_long_body_comes_in_pages_that_never_split_a_character() {
        let body = text_body("héllo wörld");
        let first = body_page(&body, 0, 4);
        assert_eq!(first["text"], "héll");
        assert_eq!(first["totalChars"], 11);
        assert_eq!(first["hasMore"], true);

        let last = body_page(&body, 8, 4);
        assert_eq!(last["text"], "rld");
        assert_eq!(last["offset"], 8);
        assert_eq!(last["hasMore"], false);

        // Past the end: nothing left, and the offset is reported where the text ends.
        let beyond = body_page(&body, 50, 4);
        assert_eq!(beyond["text"], "");
        assert_eq!(beyond["offset"], 11);
        assert_eq!(beyond["hasMore"], false);
    }

    #[test]
    fn binary_and_capture_truncated_bodies_say_so() {
        let binary = BodyData {
            text: None,
            base64: Some("AAEC".into()),
            size: 3,
            truncated: false,
        };
        let page = body_page(&binary, 0, 100);
        assert_eq!(page["binary"], true);
        assert!(page.get("text").is_none());

        let cut = BodyData {
            truncated: true,
            ..text_body("abc")
        };
        assert_eq!(body_page(&cut, 0, 100)["captureTruncated"], true);
    }
}
