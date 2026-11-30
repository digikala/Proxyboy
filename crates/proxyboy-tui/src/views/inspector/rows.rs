//! What the inspector shows of a flow, as text, from
//! `crates/proxyboy-app/src/views/inspector/mod.rs`: the rules that touched it and the
//! sentence of each banner, the rows of the Summary and Auth tables, the labels of a
//! body. No drawing here.

use proxyboy_core::flow::{BodyData, FlowSource, FlowState, Header};
use proxyboy_core::{FlowDetail, FlowSummary, Rules};
use proxyboy_logic::format::{
    format_bytes, format_clock_local, format_duration, header_value, language_for, pretty_body,
    pretty_json, BodyLanguage,
};
use proxyboy_logic::tools::{applied_rules, rule_title, AnyRule, RuleTool};

use crate::model::inspector::FindMode;

// ---------------------------------------------------------------- rules that touched it

/// `AppliedRule`, with what the inspector reads of the rule copied out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub tool: RuleTool,
    pub rule_id: Option<String>,
    pub found: Option<Found>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub title: String,
    /// A script's `answerWithoutServer`, `runOnRequest`, `runOnResponse`.
    pub script: Option<(bool, bool, bool)>,
    /// An exposed port's local port.
    pub port: Option<u16>,
}

pub fn applied(flow: &FlowSummary, rules: Option<&Rules>) -> Vec<Applied> {
    applied_rules(flow, rules)
        .into_iter()
        .map(|rule| Applied {
            tool: rule.tool,
            rule_id: rule.rule_id,
            found: rule.found.map(|found| Found {
                title: rule_title(found),
                script: match found {
                    AnyRule::Script(s) => {
                        Some((s.answer_without_server, s.run_on_request, s.run_on_response))
                    }
                    _ => None,
                },
                port: match found {
                    AnyRule::Expose(p) => Some(p.local_port),
                    _ => None,
                },
            }),
        })
        .collect()
}

pub fn tool_name(tool: RuleTool) -> &'static str {
    match tool {
        RuleTool::Mock => "mock",
        RuleTool::Redirect => "redirect",
        RuleTool::Script => "script",
        RuleTool::Expose => "expose",
    }
}

/// A piece of a banner's sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Words {
    Plain(String),
    /// A rule's name, in the weight and colour of something Proxyboy did.
    Rule(String),
    /// An address.
    Address(String),
}

/// One sentence on what a rule did to the flow. A rule deleted since is named by its
/// tool only.
pub fn banner_words(flow: &FlowDetail, rule: &Applied) -> Vec<Words> {
    use Words::*;
    let plain = |text: &str| Plain(text.to_string());
    let name = rule.found.as_ref().map(|found| Rule(found.title.clone()));
    match rule.tool {
        RuleTool::Mock => match name {
            Some(name) => vec![plain("Answered by the mock "), name, plain(".")],
            None => vec![plain("Answered by a mock.")],
        },
        RuleTool::Redirect => {
            let to = match &flow.upstream_url {
                Some(url) => Address(url.clone()),
                None => plain("the same address"),
            };
            match name {
                Some(name) => vec![
                    plain("Sent to "),
                    to,
                    plain(" by the redirect "),
                    name,
                    plain("."),
                ],
                None => vec![plain("Sent to "), to, plain(" by a redirect.")],
            }
        }
        RuleTool::Script => {
            let (Some(name), Some((answer, out, back))) =
                (name, rule.found.as_ref().and_then(|found| found.script))
            else {
                return vec![plain("Changed by a script.")];
            };
            if answer {
                return vec![plain("Answered by "), name, plain(" without the server.")];
            }
            let when = if out && back {
                "on the way out and on the way back"
            } else if out {
                "on the way out"
            } else {
                "on the way back"
            };
            vec![
                plain("Changed by the script "),
                name,
                Plain(format!(" {when}.")),
            ]
        }
        RuleTool::Expose => {
            let port = rule.found.as_ref().and_then(|found| found.port);
            let mut words = match port {
                Some(port) => vec![plain("Came in through port "), Rule(format!(":{port}"))],
                None => vec![plain("Came in through an exposed port")],
            };
            if let Some(asked) = &flow.requested_url {
                words.push(plain(", as "));
                words.push(Address(asked.clone()));
            }
            words.push(plain("."));
            words
        }
    }
}

// ---------------------------------------------------------------- rows of the tables

/// `atob`: forgiving base64, each byte one character (Latin-1), as the web view decodes.
pub fn atob(text: &str) -> Option<String> {
    let mut chars: Vec<u8> = text
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r'))
        .collect();
    if chars.len().is_multiple_of(4) {
        for _ in 0..2 {
            if chars.last() == Some(&b'=') {
                chars.pop();
            }
        }
    }
    if chars.len() % 4 == 1 {
        return None;
    }
    let value = |b: u8| -> Option<u32> {
        Some(match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for b in chars {
        buffer = (buffer << 6) | value(b)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(char::from(((buffer >> bits) & 0xff) as u8));
        }
    }
    Some(out)
}

pub fn header(name: &str, value: impl Into<String>) -> Header {
    Header {
        name: name.to_string(),
        value: value.into(),
    }
}

pub fn auth_rows(headers: &[Header]) -> Vec<Header> {
    let Some(value) = header_value(headers, "authorization").filter(|v| !v.is_empty()) else {
        return Vec::new();
    };
    let mut words = value.split(' ');
    let scheme = words.next().unwrap_or("").to_string();
    let token = words.collect::<Vec<_>>().join(" ");
    let mut rows = vec![header("Scheme", &scheme), header("Credentials", &token)];
    // Not decodable: the raw credentials row is still shown.
    if scheme.to_lowercase() == "basic" {
        if let Some(decoded) = atob(&token) {
            let mut parts = decoded.split(':');
            let user = parts.next().unwrap_or("").to_string();
            let pass = parts.collect::<Vec<_>>().join(":");
            rows.push(header("Username", user));
            rows.push(header("Password", pass));
        }
    } else if token.split('.').count() == 3 {
        // Looks like a JWT: show its claims.
        let payload = token
            .split('.')
            .nth(1)
            .unwrap_or("")
            .replace('-', "+")
            .replace('_', "/");
        if let Some(json) =
            atob(&payload).filter(|json| serde_json::from_str::<serde_json::Value>(json).is_ok())
        {
            rows.push(header("JWT payload", pretty_json(&json)));
        }
    }
    rows
}

/// `toLocaleDateString()` as en-US writes it (dates stay en-US).
fn local_date(epoch_ms: u64) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(epoch_ms as i64)
        .single()
        .map(|t| t.format("%-m/%-d/%Y").to_string())
        .unwrap_or_default()
}

/// The app writes `—` for nothing; the terminal has `-` (D7 has no em dash).
fn or_dash(text: String) -> String {
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

pub fn summary_rows(flow: &FlowDetail, applied: &[Applied]) -> Vec<Header> {
    let s = &flow.summary;
    let mut rows = vec![header("URL", &s.url)];
    // A flow that came in through an exposed port is listed under the remote URL; this
    // is what the client called.
    if let Some(requested) = &flow.requested_url {
        rows.push(header("Requested as", requested));
    }
    let status = if s.state == FlowState::Failed {
        "Failed".to_string()
    } else {
        match s.status {
            None => "Pending".to_string(),
            Some(code) => format!("{code} {}", flow.status_text.as_deref().unwrap_or(""))
                .trim()
                .to_string(),
        }
    };
    rows.extend([
        header("Method", &s.method),
        header("Status", status),
        header("Protocol", &s.http_version),
        header("Client", format!("{} ({})", s.client, s.client_addr)),
        header(
            "Came in through",
            if s.source == FlowSource::Exposed {
                "An exposed port"
            } else {
                "The proxy"
            },
        ),
        header(
            "Started",
            format!(
                "{} {}",
                local_date(s.started_at),
                format_clock_local(s.started_at)
            ),
        ),
        header("Duration", or_dash(format_duration(s.duration_ms))),
        header("Request size", format_bytes(Some(s.request_size))),
        header("Response size", or_dash(format_bytes(s.response_size))),
    ]);
    if let Some(upstream) = &flow.upstream_url {
        rows.push(header("Sent to", upstream));
    }
    if !applied.is_empty() {
        let names: Vec<String> = applied
            .iter()
            .map(|rule| match &rule.found {
                Some(found) => format!("{} {}", tool_name(rule.tool), found.title),
                None => tool_name(rule.tool).to_string(),
            })
            .collect();
        rows.push(header("Rules", names.join("\n")));
    }
    if let Some(error) = &s.error {
        rows.push(header("Error", error));
    }
    rows
}

/// `body · json` once the body is known to hold something.
pub fn body_label(body: Option<&BodyData>, content_type: Option<&str>) -> String {
    match body {
        Some(body) if body.size > 0 => match &body.text {
            None => "body · binary".to_string(),
            Some(text) => format!(
                "body · {}",
                language_label(language_for(content_type, Some(text)))
            ),
        },
        _ => "body".to_string(),
    }
}

/// The language as `BodyLanguage` is written in format.ts.
pub fn language_label(language: BodyLanguage) -> &'static str {
    match language {
        BodyLanguage::Json => "json",
        BodyLanguage::Xml => "xml",
        BodyLanguage::Html => "html",
        BodyLanguage::Javascript => "javascript",
        BodyLanguage::Css => "css",
        BodyLanguage::Http => "http",
        BodyLanguage::Text => "text",
    }
}

/// How a body will be shown, which decides whether and how it can be searched.
pub fn body_find_mode(body: Option<&BodyData>) -> FindMode {
    match body {
        Some(body) if body.size > 0 && body.text.is_some() => FindMode::Step,
        _ => FindMode::None,
    }
}

/// The media type of a content type, lower-cased, without its parameters.
pub fn media_type(content_type: Option<&str>) -> String {
    content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

/// The body as the code view shows it, and its language.
pub fn pretty(body: Option<&BodyData>, content_type: Option<&str>) -> (String, BodyLanguage) {
    let text = body.and_then(|b| b.text.as_deref());
    let language = language_for(content_type, text);
    (
        text.filter(|t| !t.is_empty())
            .map(|t| pretty_body(t, language))
            .unwrap_or_default(),
        language,
    )
}

/// `12:04:11.208 · 167 ms · 4.4 KB · from 192.168.1.44 (Pixel 8)`
pub fn meta(flow: &FlowSummary, device: Option<String>) -> String {
    let mut parts = vec![format_clock_local(flow.started_at)];
    if flow.state == FlowState::Pending {
        parts.push("pending".to_string());
    } else {
        parts.push(format_duration(flow.duration_ms));
        parts.push(format_bytes(flow.response_size));
    }
    parts.push(match device {
        Some(device) => format!("from {} ({device})", flow.client),
        None => format!("from {}", flow.client),
    });
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atob_is_forgiving_as_the_web_view_is() {
        assert_eq!(atob("dXNlcjpwYXNz").as_deref(), Some("user:pass"));
        assert_eq!(atob("dXNlcjpwYXM").as_deref(), Some("user:pas"));
        assert_eq!(atob("dXNl cjpw\nYXNz").as_deref(), Some("user:pass"));
        assert_eq!(atob("YQ==").as_deref(), Some("a"));
        assert_eq!(atob("Y"), None);
        assert_eq!(atob("a-b_"), None);
    }

    #[test]
    fn basic_credentials_are_decoded() {
        let rows = auth_rows(&[header("Authorization", "Basic dXNlcjpwYTpzcw==")]);
        let shown: Vec<(&str, &str)> = rows
            .iter()
            .map(|r| (r.name.as_str(), r.value.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Scheme", "Basic"),
                ("Credentials", "dXNlcjpwYTpzcw=="),
                ("Username", "user"),
                ("Password", "pa:ss"),
            ]
        );
    }

    #[test]
    fn a_jwt_shows_its_claims() {
        // {"sub":"1","n":2}
        let token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIiwibiI6Mn0.sig";
        let rows = auth_rows(&[header("authorization", format!("Bearer {token}"))]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].name, "JWT payload");
        assert_eq!(rows[2].value, "{\n  \"sub\": \"1\",\n  \"n\": 2\n}");
        assert_eq!(
            auth_rows(&[header("authorization", "Bearer a.%.c")]).len(),
            2
        );
        assert!(auth_rows(&[]).is_empty());
    }

    #[test]
    fn labels_of_bodies() {
        let body = |text: Option<&str>, size: u64| BodyData {
            text: text.map(String::from),
            base64: None,
            size,
            truncated: false,
        };
        assert_eq!(body_label(None, None), "body");
        assert_eq!(body_label(Some(&body(Some(""), 0)), None), "body");
        assert_eq!(body_label(Some(&body(None, 3)), None), "body · binary");
        assert_eq!(
            body_label(Some(&body(Some("{}"), 2)), Some("text/plain")),
            "body · json"
        );
        assert_eq!(media_type(Some("Image/PNG; q=1")), "image/png");
    }
}
