//! Captured request/response pairs and their serialized forms.
//!
//! The serde shapes here are the contract with the UI (`src/lib/types.ts`).

use crate::trace::TraceLine;
use base64::Engine as _;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::io::Read;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowState {
    Pending,
    Completed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowSource {
    Proxy,
    Exposed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowTag {
    Mock,
    Redirect,
    Expose,
    Script,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSummary {
    pub id: u64,
    pub method: String,
    pub url: String,
    pub scheme: String,
    pub host: String,
    pub path: String,
    pub client: String,
    pub client_addr: String,
    pub status: Option<u16>,
    pub state: FlowState,
    pub started_at: u64,
    pub duration_ms: Option<u64>,
    pub request_size: u64,
    pub response_size: Option<u64>,
    pub request_content_type: Option<String>,
    pub response_content_type: Option<String>,
    pub http_version: String,
    pub source: FlowSource,
    pub tags: Vec<FlowTag>,
    /// The rules that acted on the flow, one per entry of `tags` and in the same order,
    /// so the rule behind a tag can be opened and its flows counted.
    pub rule_ids: Vec<String>,
    pub is_websocket: bool,
    pub error: Option<String>,
}

impl FlowSummary {
    /// Records that a rule of this kind acted on the flow.
    pub fn touched_by(&mut self, tag: FlowTag, rule_id: &str) {
        self.tags.push(tag);
        self.rule_ids.push(rule_id.to_string());
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Header {
    pub name: String,
    pub value: String,
}

/// Body bytes exactly as they crossed the wire (still content-encoded).
#[derive(Clone, Debug, Default)]
pub struct CapturedBody {
    /// Reference-counted, so cloning a flow (for the detail view or a search) copies no body bytes.
    pub data: Bytes,
    /// Total size seen, which exceeds `data.len()` when the capture cap was hit.
    pub size: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BodyData {
    pub text: Option<String>,
    pub base64: Option<String>,
    pub size: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub struct Flow {
    pub summary: FlowSummary,
    pub request_headers: Vec<Header>,
    pub response_headers: Vec<Header>,
    pub request_body: Option<CapturedBody>,
    pub response_body: Option<CapturedBody>,
    pub status_text: Option<String>,
    /// Where the request was really sent, when a rule changed its destination.
    pub upstream_url: Option<String>,
    /// The URL the client typed, when it differs from the one shown: a request on an
    /// exposed port is listed under its remote URL, not `http://localhost:<port>/...`.
    pub requested_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowDetail {
    #[serde(flatten)]
    pub summary: FlowSummary,
    pub request_headers: Vec<Header>,
    pub response_headers: Vec<Header>,
    pub request_body: Option<BodyData>,
    pub response_body: Option<BodyData>,
    pub status_text: Option<String>,
    pub upstream_url: Option<String>,
    pub requested_url: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FlowEvent {
    Upsert {
        flows: Vec<FlowSummary>,
    },
    /// New trace lines, or changed ones (a line is renamed once its sender is known).
    TraceLines {
        lines: Vec<TraceLine>,
    },
    /// Flows and trace lines share one id sequence, so this covers both.
    Removed {
        ids: Vec<u64>,
    },
    Cleared,
}

impl Flow {
    pub fn detail(&self) -> FlowDetail {
        FlowDetail {
            summary: self.summary.clone(),
            request_headers: self.request_headers.clone(),
            response_headers: self.response_headers.clone(),
            request_body: self
                .request_body
                .as_ref()
                .map(|b| b.decode(&self.request_headers)),
            response_body: self
                .response_body
                .as_ref()
                .map(|b| b.decode(&self.response_headers)),
            status_text: self.status_text.clone(),
            upstream_url: self.upstream_url.clone(),
            requested_url: self.requested_url.clone(),
        }
    }
}

/// Which part of a flow a full-text search looks at.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchScope {
    /// URL, headers and bodies of both request and response.
    Any,
    RequestHeader,
    ResponseHeader,
    RequestBody,
    ResponseBody,
}

impl Flow {
    /// Case-insensitive substring search. `needle` must already be lower-case.
    pub fn contains(&self, needle: &str, scope: SearchScope) -> bool {
        let request_body =
            || body_contains(self.request_body.as_ref(), &self.request_headers, needle);
        let response_body =
            || body_contains(self.response_body.as_ref(), &self.response_headers, needle);
        match scope {
            SearchScope::RequestHeader => headers_contain(&self.request_headers, needle),
            SearchScope::ResponseHeader => headers_contain(&self.response_headers, needle),
            SearchScope::RequestBody => request_body(),
            SearchScope::ResponseBody => response_body(),
            // Cheapest checks first; bodies have to be decompressed.
            SearchScope::Any => {
                self.summary.url.to_lowercase().contains(needle)
                    || headers_contain(&self.request_headers, needle)
                    || headers_contain(&self.response_headers, needle)
                    || request_body()
                    || response_body()
            }
        }
    }
}

/// Matches a header's name, its value, or the two written as "name: value".
fn headers_contain(headers: &[Header], needle: &str) -> bool {
    headers.iter().any(|h| {
        format!("{}: {}", h.name, h.value)
            .to_lowercase()
            .contains(needle)
    })
}

fn body_contains(body: Option<&CapturedBody>, headers: &[Header], needle: &str) -> bool {
    let Some(body) = body else { return false };
    if body.data.is_empty() {
        return false;
    }
    // Media is not text; decoding megabytes of it for a text search would only cost time.
    let content_type = header_value(headers, "content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if ["image/", "video/", "audio/", "font/"]
        .iter()
        .any(|prefix| content_type.starts_with(prefix))
    {
        return false;
    }
    let encoding = header_value(headers, "content-encoding")
        .unwrap_or("")
        .to_ascii_lowercase();
    let decoded = decode_content(&body.data, &encoding);
    String::from_utf8_lossy(&decoded)
        .to_lowercase()
        .contains(needle)
}

pub fn header_value<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

impl CapturedBody {
    /// Removes the content encoding and returns text when the result is UTF-8, base64 otherwise.
    pub fn decode(&self, headers: &[Header]) -> BodyData {
        let encoding = header_value(headers, "content-encoding")
            .unwrap_or("")
            .to_ascii_lowercase();
        let decoded = decode_content(&self.data, &encoding);
        let (text, base64) = match String::from_utf8(decoded) {
            Ok(text) => (Some(text), None),
            Err(err) => {
                let bytes = err.into_bytes();
                // A capture cut mid-character is still text; only the tail is lost.
                match std::str::from_utf8(&bytes) {
                    Err(e) if self.truncated && e.error_len().is_none() => (
                        Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()),
                        None,
                    ),
                    _ => (
                        None,
                        Some(base64::engine::general_purpose::STANDARD.encode(&bytes)),
                    ),
                }
            }
        };
        BodyData {
            text,
            base64,
            size: self.size,
            truncated: self.truncated,
        }
    }
}

/// Best effort: a truncated or corrupt stream yields whatever decoded before the error.
pub(crate) fn decode_content(data: &[u8], encoding: &str) -> Vec<u8> {
    let mut out = Vec::new();
    // Encodings are listed in the order applied, so undo them right to left.
    let mut current = data.to_vec();
    for coding in encoding
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .rev()
    {
        out.clear();
        let result = match coding {
            "gzip" | "x-gzip" => {
                flate2::read::MultiGzDecoder::new(&current[..]).read_to_end(&mut out)
            }
            "deflate" => {
                // Servers send either zlib-wrapped or raw deflate under this name.
                let zlib = flate2::read::ZlibDecoder::new(&current[..]).read_to_end(&mut out);
                if zlib.is_err() && out.is_empty() {
                    flate2::read::DeflateDecoder::new(&current[..]).read_to_end(&mut out)
                } else {
                    zlib
                }
            }
            "br" => brotli::Decompressor::new(&current[..], 4096).read_to_end(&mut out),
            "zstd" => match zstd::stream::read::Decoder::new(&current[..]) {
                Ok(mut decoder) => decoder.read_to_end(&mut out),
                Err(e) => Err(e),
            },
            "identity" => {
                out.extend_from_slice(&current);
                Ok(out.len())
            }
            // Unknown coding: show the raw bytes rather than nothing.
            _ => return current,
        };
        if result.is_err() && out.is_empty() {
            return current;
        }
        current = std::mem::take(&mut out);
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn decodes_gzip_to_text() {
        let body = CapturedBody {
            data: gzip(b"{\"ok\":true}").into(),
            size: 31,
            truncated: false,
        };
        let headers = vec![Header {
            name: "Content-Encoding".into(),
            value: "gzip".into(),
        }];
        let decoded = body.decode(&headers);
        assert_eq!(decoded.text.as_deref(), Some("{\"ok\":true}"));
        assert!(decoded.base64.is_none());
    }

    #[test]
    fn binary_becomes_base64() {
        let body = CapturedBody {
            data: vec![0xff, 0xd8, 0xff, 0x00].into(),
            size: 4,
            truncated: false,
        };
        let decoded = body.decode(&[]);
        assert!(decoded.text.is_none());
        assert_eq!(decoded.base64.as_deref(), Some("/9j/AA=="));
    }

    #[test]
    fn truncated_gzip_keeps_the_decoded_prefix() {
        let text = "hello world ".repeat(2000);
        let mut data = gzip(text.as_bytes());
        data.truncate(data.len() / 2);
        let body = CapturedBody {
            data: data.into(),
            size: 99,
            truncated: true,
        };
        let headers = vec![Header {
            name: "content-encoding".into(),
            value: "gzip".into(),
        }];
        let decoded = body.decode(&headers).text.expect("text");
        assert!(decoded.starts_with("hello world hello world"));
        assert!(decoded.len() < text.len());
    }

    fn sample_flow() -> Flow {
        let header = |name: &str, value: &str| Header {
            name: name.into(),
            value: value.into(),
        };
        Flow {
            summary: FlowSummary {
                id: 1,
                method: "POST".into(),
                url: "https://api.example.com/v1/Orders?page=2".into(),
                scheme: "https".into(),
                host: "api.example.com".into(),
                path: "/v1/Orders?page=2".into(),
                client: "test".into(),
                client_addr: "127.0.0.1:1".into(),
                status: Some(200),
                state: FlowState::Completed,
                started_at: 0,
                duration_ms: Some(1),
                request_size: 0,
                response_size: None,
                request_content_type: None,
                response_content_type: None,
                http_version: "HTTP/1.1".into(),
                source: FlowSource::Proxy,
                tags: vec![],
                rule_ids: vec![],
                is_websocket: false,
                error: None,
            },
            request_headers: vec![
                header("Authorization", "Bearer SECRET-token"),
                header("content-type", "application/json"),
            ],
            response_headers: vec![
                header("content-type", "application/json"),
                header("content-encoding", "gzip"),
                header("X-Trace", "abc123"),
            ],
            request_body: Some(CapturedBody {
                data: Bytes::from_static(br#"{"coupon":"BlackFriday"}"#),
                size: 24,
                truncated: false,
            }),
            response_body: Some(CapturedBody {
                data: gzip(br#"{"total": 4200, "currency": "IRR"}"#).into(),
                size: 50,
                truncated: false,
            }),
            status_text: None,
            upstream_url: None,
            requested_url: None,
        }
    }

    #[test]
    fn search_respects_the_scope() {
        let flow = sample_flow();
        // Needles are lower-cased by the caller; the haystack's case does not matter.
        assert!(flow.contains("blackfriday", SearchScope::RequestBody));
        assert!(!flow.contains("blackfriday", SearchScope::ResponseBody));
        assert!(flow.contains("secret-token", SearchScope::RequestHeader));
        assert!(!flow.contains("secret-token", SearchScope::ResponseHeader));
        assert!(
            flow.contains("x-trace: abc", SearchScope::ResponseHeader),
            "name and value can be searched together"
        );
    }

    #[test]
    fn search_looks_inside_compressed_bodies() {
        let flow = sample_flow();
        assert!(flow.contains("\"currency\": \"irr\"", SearchScope::ResponseBody));
        assert!(!flow.contains("usd", SearchScope::ResponseBody));
    }

    #[test]
    fn any_scope_covers_url_headers_and_bodies() {
        let flow = sample_flow();
        for needle in ["/v1/orders", "bearer", "abc123", "blackfriday", "4200"] {
            assert!(flow.contains(needle, SearchScope::Any), "{needle}");
        }
        assert!(!flow.contains("nowhere", SearchScope::Any));
    }

    #[test]
    fn media_bodies_are_not_searched() {
        let mut flow = sample_flow();
        flow.response_headers = vec![Header {
            name: "content-type".into(),
            value: "image/png".into(),
        }];
        flow.response_body = Some(CapturedBody {
            data: Bytes::from_static(b"PNG...needle..."),
            size: 15,
            truncated: false,
        });
        assert!(!flow.contains("needle", SearchScope::ResponseBody));
    }

    #[test]
    fn events_serialize_with_a_type_tag() {
        let json = serde_json::to_string(&FlowEvent::Removed { ids: vec![3] }).unwrap();
        assert_eq!(json, r#"{"type":"removed","ids":[3]}"#);
        assert_eq!(
            serde_json::to_string(&FlowEvent::Cleared).unwrap(),
            r#"{"type":"cleared"}"#
        );
        assert_eq!(
            serde_json::to_string(&FlowEvent::TraceLines { lines: vec![] }).unwrap(),
            r#"{"type":"traceLines","lines":[]}"#
        );
        let tags = [
            FlowTag::Mock,
            FlowTag::Redirect,
            FlowTag::Script,
            FlowTag::Expose,
        ];
        assert_eq!(
            serde_json::to_string(&tags).unwrap(),
            r#"["mock","redirect","script","expose"]"#
        );
        assert_eq!(
            serde_json::to_string(&[FlowSource::Proxy, FlowSource::Exposed]).unwrap(),
            r#"["proxy","exposed"]"#
        );
    }
}
