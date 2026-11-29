//! Mock: answer a request from a local file or directory.

use super::matcher::{literal_path_prefix, MatchMode};
use super::{MockRule, MockTarget};
use std::path::{Component, Path, PathBuf};

/// A response assembled from local data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalResponse {
    pub status: u16,
    pub reason: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl LocalResponse {
    fn text(status: u16, message: String) -> Self {
        Self {
            status,
            reason: None,
            headers: vec![("content-type".into(), "text/plain; charset=utf-8".into())],
            body: message.into_bytes(),
        }
    }
}

/// Headers the proxy recomputes for a mocked response.
const DROPPED_HEADERS: [&str; 4] = [
    "content-length",
    "transfer-encoding",
    "content-encoding",
    "connection",
];

/// Parses "HTTP message format": status line, headers, blank line, body.
/// Returns `None` when the data does not start with an HTTP status line.
pub fn parse_http_message(raw: &[u8]) -> Option<LocalResponse> {
    if !raw.starts_with(b"HTTP/") {
        return None;
    }
    // The head ends at the first blank line; both LF and CRLF files are accepted.
    let (head_end, body_start) = find_blank_line(raw).unwrap_or((raw.len(), raw.len()));
    let head = std::str::from_utf8(&raw[..head_end]).ok()?;
    let mut lines = head.lines();

    let mut status_line = lines.next()?.splitn(3, ' ');
    let _version = status_line.next()?;
    let status: u16 = status_line.next()?.trim().parse().ok()?;
    if !(100..=999).contains(&status) {
        return None;
    }
    let reason = status_line
        .next()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());

    let mut headers = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || DROPPED_HEADERS.iter().any(|d| d.eq_ignore_ascii_case(name)) {
            continue;
        }
        headers.push((name.to_string(), value.trim().to_string()));
    }
    Some(LocalResponse {
        status,
        reason,
        headers,
        body: raw[body_start..].to_vec(),
    })
}

/// Returns (end of head, start of body) for the first blank line.
fn find_blank_line(raw: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\n' {
            if raw.get(i + 1) == Some(&b'\n') {
                return Some((i, i + 2));
            }
            if raw.get(i + 1) == Some(&b'\r') && raw.get(i + 2) == Some(&b'\n') {
                return Some((i, i + 3));
            }
        }
        i += 1;
    }
    None
}

pub fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "json" => "application/json; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "txt" | "http" | "md" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

/// Builds the response for `rule`. `request_path` is the request's path without the query.
/// Problems (missing file, path outside the directory) become error responses so the
/// developer sees them in the client and in the captured flow.
pub async fn respond(rule: &MockRule, request_path: &str) -> LocalResponse {
    match &rule.target {
        MockTarget::File { path, .. } => from_file(Path::new(path), true).await,
        MockTarget::Directory { path } => {
            let prefix = match rule.matcher.mode {
                // A regex has no literal prefix, so the whole request path is used.
                MatchMode::Regex => "/".to_string(),
                _ => literal_path_prefix(&rule.matcher.url),
            };
            match resolve_in_directory(Path::new(path), &prefix, request_path) {
                Some(file) => from_file(&file, false).await,
                None => LocalResponse::text(
                    403,
                    format!("Proxyboy mock: {request_path} points outside {path}"),
                ),
            }
        }
    }
}

async fn from_file(path: &Path, allow_http_message: bool) -> LocalResponse {
    let mut path = path.to_path_buf();
    if tokio::fs::metadata(&path)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        path.push("index.html");
    }
    match tokio::fs::read(&path).await {
        Ok(data) => {
            if allow_http_message {
                if let Some(response) = parse_http_message(&data) {
                    return response;
                }
            }
            LocalResponse {
                status: 200,
                reason: None,
                headers: vec![("content-type".into(), content_type_for(&path).into())],
                body: data,
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => LocalResponse::text(
            404,
            format!("Proxyboy mock: file not found: {}", path.display()),
        ),
        Err(err) => LocalResponse::text(
            500,
            format!("Proxyboy mock: cannot read {}: {err}", path.display()),
        ),
    }
}

/// Maps the part of `request_path` after `prefix` into `dir`. `None` if it would escape `dir`.
fn resolve_in_directory(dir: &Path, prefix: &str, request_path: &str) -> Option<PathBuf> {
    // The prefix's own last segment is a file-name stem, not a folder: for the pattern
    // ".../static/js/app?.js" files resolve relative to ".../static/js/".
    let folder = &prefix[..prefix.rfind('/').map(|i| i + 1).unwrap_or(0)];
    let relative = request_path
        .strip_prefix(folder)
        .unwrap_or(request_path.trim_start_matches('/'));
    let decoded = percent_decode(relative);
    let mut out = dir.to_path_buf();
    for component in Path::new(decoded.trim_start_matches('/')).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            // "..", absolute roots and prefixes could leave the mapped directory.
            _ => return None,
        }
    }
    Some(out)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(value) = hex {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::matcher::Matcher;

    #[test]
    fn parses_status_headers_and_body() {
        let raw = b"HTTP/1.1 201 Created\ncontent-type: application/json\nX-Trace: abc\nContent-Length: 999\n\n{\"id\": 7}\n";
        let parsed = parse_http_message(raw).unwrap();
        assert_eq!(parsed.status, 201);
        assert_eq!(parsed.reason.as_deref(), Some("Created"));
        assert_eq!(
            parsed.headers,
            vec![
                ("content-type".to_string(), "application/json".to_string()),
                ("X-Trace".to_string(), "abc".to_string())
            ]
        );
        assert_eq!(parsed.body, b"{\"id\": 7}\n");
    }

    #[test]
    fn accepts_crlf_and_a_missing_body() {
        let parsed = parse_http_message(b"HTTP/1.1 204 No Content\r\nx-a: 1\r\n\r\n").unwrap();
        assert_eq!(parsed.status, 204);
        assert_eq!(parsed.headers.len(), 1);
        assert!(parsed.body.is_empty());

        let no_blank_line = parse_http_message(b"HTTP/1.1 404 Not Found\nx-a: 1").unwrap();
        assert_eq!(no_blank_line.status, 404);
        assert!(no_blank_line.body.is_empty());
    }

    #[test]
    fn blank_lines_inside_the_body_are_kept() {
        let parsed = parse_http_message(b"HTTP/1.1 200 OK\n\nline one\n\nline three").unwrap();
        assert_eq!(parsed.body, b"line one\n\nline three");
    }

    #[test]
    fn plain_bodies_are_not_http_messages() {
        assert!(parse_http_message(b"{\"a\": 1}").is_none());
        assert!(parse_http_message(b"HTTP/1.1 nonsense\n\n").is_none());
    }

    #[test]
    fn directory_lookup_is_relative_to_the_pattern_prefix() {
        let dir = Path::new("/srv/mock");
        assert_eq!(
            resolve_in_directory(dir, "/assets/", "/assets/js/app.js"),
            Some(PathBuf::from("/srv/mock/js/app.js"))
        );
        assert_eq!(
            resolve_in_directory(dir, "/static/js/app", "/static/js/app1.js"),
            Some(PathBuf::from("/srv/mock/app1.js"))
        );
        assert_eq!(
            resolve_in_directory(dir, "/", "/a%20b.json"),
            Some(PathBuf::from("/srv/mock/a b.json"))
        );
    }

    #[test]
    fn directory_lookup_rejects_traversal() {
        let dir = Path::new("/srv/mock");
        assert_eq!(
            resolve_in_directory(dir, "/assets/", "/assets/../../etc/passwd"),
            None
        );
        assert_eq!(
            resolve_in_directory(dir, "/assets/", "/assets/%2e%2e/secret"),
            None
        );
    }

    #[tokio::test]
    async fn serves_plain_files_with_a_type_from_the_extension() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("user.json");
        tokio::fs::write(&file, b"{\"name\":\"x\"}").await.unwrap();
        let rule = MockRule {
            id: "r".into(),
            name: "r".into(),
            enabled: true,
            matcher: Matcher::default(),
            delay_ms: 0,
            target: MockTarget::File {
                path: file.to_string_lossy().into_owned(),
                managed: false,
            },
        };
        let response = respond(&rule, "/anything").await;
        assert_eq!(response.status, 200);
        assert_eq!(response.headers[0].1, "application/json; charset=utf-8");
        assert_eq!(response.body, b"{\"name\":\"x\"}");
    }

    #[tokio::test]
    async fn missing_file_is_a_404_that_names_the_path() {
        let rule = MockRule {
            id: "r".into(),
            name: "r".into(),
            enabled: true,
            matcher: Matcher::default(),
            delay_ms: 0,
            target: MockTarget::File {
                path: "/nonexistent/proxyboy/x.json".into(),
                managed: false,
            },
        };
        let response = respond(&rule, "/").await;
        assert_eq!(response.status, 404);
        assert!(String::from_utf8(response.body)
            .unwrap()
            .contains("/nonexistent/proxyboy/x.json"));
    }
}
