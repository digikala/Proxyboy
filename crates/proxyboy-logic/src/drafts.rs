//! New rules and the helpers the rule editors share. Port of `src/features/drafts.ts`.
//!
//! The ids come in as a parameter (`format::new_id()` in the TS): this module draws no
//! random numbers.

use proxyboy_core::rules::matcher::{MatchMode, Matcher};
use proxyboy_core::rules::{ExposedPort, MockRule, MockTarget, RedirectRule, ScriptRule};

pub fn empty_matcher() -> Matcher {
    Matcher {
        url: String::new(),
        method: "ANY".to_string(),
        mode: MatchMode::Wildcard,
        include_subpaths: false,
    }
}

pub fn new_mock_rule(id: String) -> MockRule {
    MockRule {
        id,
        name: "Untitled".to_string(),
        enabled: true,
        matcher: empty_matcher(),
        delay_ms: 0,
        target: MockTarget::File {
            path: String::new(),
            managed: true,
        },
    }
}

pub fn new_redirect_rule(id: String) -> RedirectRule {
    RedirectRule {
        id,
        name: "Untitled".to_string(),
        enabled: true,
        matcher: empty_matcher(),
        to_scheme: String::new(),
        to_host: String::new(),
        to_port: None,
        to_path: String::new(),
        to_query: String::new(),
        preserve_host: false,
    }
}

pub fn new_exposed_port(id: String) -> ExposedPort {
    ExposedPort {
        id,
        name: "Untitled".to_string(),
        enabled: true,
        local_port: 4000,
        remote_host: String::new(),
        remote_port: 443,
        preserve_host: false,
        force_ssl: false,
        target_header: String::new(),
        targets: Vec::new(),
        any_domain: false,
        paired_only: false,
    }
}

/// File extension for an editor-managed mock file; a plain body gets its content type from it.
pub fn extension_for(content: &str) -> &'static str {
    // JS `trimStart` also takes the byte order mark.
    let head = content.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if head.starts_with("HTTP/") {
        return "http";
    }
    if head.starts_with('{') || head.starts_with('[') {
        return "json";
    }
    if head.starts_with('<') {
        let lower = head.to_lowercase();
        return if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
            "html"
        } else {
            "xml"
        };
    }
    "txt"
}

/// What `new URL(..)` makes of an address, as far as `split_host_url` reads it.
struct ParsedUrl {
    hostname: String,
    /// Empty when absent or the scheme's default.
    port: String,
    pathname: String,
    /// With its leading `?`, empty when there is no query or it is empty.
    search: String,
}

fn default_port(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        "ftp" => Some("21"),
        _ => None,
    }
}

fn percent_encode(text: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::new();
    let mut buf = [0u8; 4];
    for c in text.chars() {
        if c.is_ascii() && !c.is_ascii_control() && c != ' ' && keep(c) {
            out.push(c);
        } else {
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// The slice of WHATWG URL parsing `splitHostUrl` needs: `scheme://[user@]host[:port][/path][?query][#hash]`.
/// None where `new URL` would throw (or this reading is not sure of it).
fn parse_url(input: &str) -> Option<ParsedUrl> {
    let (scheme, rest) = input.split_once("://")?;
    let scheme = scheme.to_lowercase();
    let special = matches!(
        scheme.as_str(),
        "http" | "https" | "ws" | "wss" | "ftp" | "file"
    );
    let is_end = |c: char| c == '/' || c == '?' || c == '#' || (special && c == '\\');
    let end = rest.find(is_end).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);

    let (host, port_text) = if authority.starts_with('[') {
        let close = authority.find(']')?;
        let after = &authority[close + 1..];
        let port = match after {
            "" => "",
            _ => after.strip_prefix(':')?,
        };
        (authority[..=close].to_lowercase(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_lowercase(), p),
            None => (authority.to_lowercase(), ""),
        }
    };
    if host.is_empty() && special {
        return None;
    }
    if !host.starts_with('[')
        && host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "#%/:<>?@[\\]^|".contains(c))
    {
        return None;
    }
    let port = if port_text.is_empty() {
        String::new()
    } else {
        if !port_text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number: u32 = port_text.trim_start_matches('0').parse().unwrap_or(
            if port_text.trim_start_matches('0').is_empty() {
                0
            } else {
                u32::MAX
            },
        );
        if number > 65535 {
            return None;
        }
        if default_port(&scheme) == Some(number.to_string().as_str()) {
            String::new()
        } else {
            number.to_string()
        }
    };

    // Hash first, then query, then path.
    let tail = tail.split('#').next().unwrap_or("");
    let (path_raw, query_raw) = match tail.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (tail, None),
    };
    let path_raw = if special {
        path_raw.replace('\\', "/")
    } else {
        path_raw.to_string()
    };
    let mut segments: Vec<String> = Vec::new();
    if let Some(after_slash) = path_raw.strip_prefix('/') {
        let parts: Vec<&str> = after_slash.split('/').collect();
        for (index, part) in parts.iter().enumerate() {
            let last = index + 1 == parts.len();
            match *part {
                "." | "%2e" | "%2E" => {
                    if last {
                        segments.push(String::new());
                    }
                }
                ".." | ".%2e" | "%2e." | "%2e%2e" | ".%2E" | "%2E." | "%2E%2E" => {
                    segments.pop();
                    if last {
                        segments.push(String::new());
                    }
                }
                other => segments.push(percent_encode(other, |c| !"\"#<>?`{}".contains(c))),
            }
        }
    }
    let pathname = if segments.is_empty() {
        if special {
            "/".to_string()
        } else {
            String::new()
        }
    } else {
        format!("/{}", segments.join("/"))
    };
    let search = match query_raw {
        Some(q) if !q.is_empty() => format!(
            "?{}",
            percent_encode(q, |c| !"\"#<>".contains(c) && !(special && c == '\''))
        ),
        _ => String::new(),
    };
    Some(ParsedUrl {
        hostname: host,
        port,
        pathname,
        search,
    })
}

/// Takes apart a URL typed or pasted where a redirect's host goes, such as
/// `https://stage.example.com:8443/api/?debug=1`: the host stays in the field, and the
/// protocol, port, path and query go to their own fields where those are still empty.
/// A plain host name is left as it is.
pub fn split_host_url(rule: &RedirectRule) -> RedirectRule {
    let text = rule.to_host.trim();
    // A bare host has none of these; an IPv6 address in brackets has only colons inside them.
    let has_port_tail = text.rfind(':').is_some_and(|at| {
        at + 1 < text.len() && text[at + 1..].bytes().all(|b| b.is_ascii_digit())
    });
    if !text.contains(['/', '?', '#']) && !has_port_tail {
        return rule.clone();
    }
    let scheme = text.split_once("://").and_then(|(s, _)| {
        let mut chars = s.chars();
        let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
        ok.then(|| s.to_lowercase())
    });
    let Some(url) = parse_url(&if scheme.is_some() {
        text.to_string()
    } else {
        format!("http://{text}")
    }) else {
        return rule.clone();
    };
    if url.hostname.is_empty() {
        return rule.clone();
    }
    let protocol = match scheme.as_deref() {
        Some("https" | "wss") => "https",
        Some("http" | "ws") => "http",
        _ => "",
    };
    // "https://host/" names a server, not the path "/".
    let path = if url.pathname == "/" {
        ""
    } else {
        url.pathname.as_str()
    };
    RedirectRule {
        to_host: url.hostname,
        to_scheme: if rule.to_scheme.is_empty() {
            protocol.to_string()
        } else {
            rule.to_scheme.clone()
        },
        to_port: rule.to_port.or(if url.port.is_empty() {
            None
        } else {
            url.port.parse().ok()
        }),
        to_path: if rule.to_path.trim().is_empty() {
            path.to_string()
        } else {
            rule.to_path.clone()
        },
        to_query: if rule.to_query.trim().is_empty() {
            url.search.strip_prefix('?').unwrap_or("").to_string()
        } else {
            rule.to_query.clone()
        },
        ..rule.clone()
    }
}

/// Starting point for a new script: both functions, with the common edits as comments.
pub const SCRIPT_TEMPLATE: &str = r##"// Runs before the request is sent to the server (when "Request" is ticked).
// Change request.method, scheme, host, port, path, queries, headers or body, then return it.
async function onRequest(context, url, request) {
  // console.log(request);
  console.log(url);

  // Add or change a header (names are case-insensitive)
  // request.headers["X-Debug"] = "1";

  // Add or change a query parameter
  // request.queries["page"] = "2";

  // Edit the body. JSON and form bodies arrive as objects, other text as a string.
  // request.body.name = "changed";

  return request;
}

// Runs before the response goes back to the client (when "Response" is ticked).
// Change response.statusCode, headers or body, then return it.
async function onResponse(context, url, request, response) {
  // console.log(response.statusCode, response.body);

  // response.statusCode = 500;
  // response.headers["Content-Type"] = "application/json";
  // response.body.items = [];

  // Or answer with the contents of a file
  // response.bodyFilePath = "~/Desktop/mock.json";

  return response;
}
"##;

pub fn new_script_rule(id: String) -> ScriptRule {
    ScriptRule {
        id,
        name: "Untitled".to_string(),
        enabled: true,
        matcher: empty_matcher(),
        run_on_request: true,
        run_on_response: true,
        answer_without_server: false,
        code: SCRIPT_TEMPLATE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redirect(host: &str) -> RedirectRule {
        RedirectRule {
            to_host: host.to_string(),
            ..new_redirect_rule("r".into())
        }
    }

    #[test]
    fn new_rules_start_untitled_and_on() {
        let mock = new_mock_rule("m".into());
        assert_eq!(
            (
                mock.name.as_str(),
                mock.enabled,
                mock.matcher.method.as_str()
            ),
            ("Untitled", true, "ANY")
        );
        assert_eq!(
            mock.target,
            MockTarget::File {
                path: String::new(),
                managed: true
            }
        );
        assert_eq!(new_exposed_port("e".into()).local_port, 4000);
        assert!(new_script_rule("s".into())
            .code
            .starts_with("// Runs before the request"));
    }

    #[test]
    fn extension_follows_the_first_characters() {
        assert_eq!(extension_for("  HTTP/1.1 200 OK"), "http");
        assert_eq!(extension_for("\n[1]"), "json");
        assert_eq!(extension_for("{}"), "json");
        assert_eq!(extension_for("<!DOCTYPE html><p>"), "html");
        assert_eq!(extension_for("<HTML>"), "html");
        assert_eq!(extension_for("<a/>"), "xml");
        assert_eq!(extension_for("hello"), "txt");
    }

    #[test]
    fn a_bare_host_is_left_alone() {
        let rule = redirect("stage.example.com");
        assert_eq!(split_host_url(&rule), rule);
        let rule = redirect("[::1]");
        assert_eq!(split_host_url(&rule), rule);
    }

    #[test]
    fn a_url_in_the_host_field_fills_the_empty_fields() {
        let split = split_host_url(&redirect("https://stage.example.com:8443/api/?debug=1"));
        assert_eq!(
            (
                split.to_host.as_str(),
                split.to_scheme.as_str(),
                split.to_port,
                split.to_path.as_str(),
                split.to_query.as_str()
            ),
            ("stage.example.com", "https", Some(8443), "/api/", "debug=1")
        );
        // "https://host/" names a server, not the path "/".
        assert_eq!(split_host_url(&redirect("https://host/")).to_path, "");
        // A scheme's own port is not a port.
        assert_eq!(
            split_host_url(&redirect("https://host:443/x")).to_port,
            None
        );
        // Host and port without a scheme.
        let split = split_host_url(&redirect("localhost:3000"));
        assert_eq!(
            (
                split.to_host.as_str(),
                split.to_scheme.as_str(),
                split.to_port
            ),
            ("localhost", "", Some(3000))
        );
    }

    #[test]
    fn filled_fields_win_over_the_url() {
        let rule = RedirectRule {
            to_scheme: "http".into(),
            to_port: Some(1),
            to_path: "/keep".into(),
            to_query: "k=1".into(),
            ..redirect("https://h:2/p?q=2")
        };
        let split = split_host_url(&rule);
        assert_eq!(
            (
                split.to_host.as_str(),
                split.to_scheme.as_str(),
                split.to_port,
                split.to_path.as_str(),
                split.to_query.as_str()
            ),
            ("h", "http", Some(1), "/keep", "k=1")
        );
    }

    #[test]
    fn an_address_that_does_not_parse_is_left_alone() {
        let rule = redirect("bad host/x");
        assert_eq!(split_host_url(&rule), rule);
        let rule = redirect("host:99999");
        assert_eq!(split_host_url(&rule), rule);
    }
}
