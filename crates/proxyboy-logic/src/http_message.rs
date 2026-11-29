//! Syntax colouring and editing help for a raw HTTP message, as edited on the Mock screen
//! and shown in the Raw tabs. Port of `src/lib/httpMessageLanguage.ts` (the tokeniser,
//! `detect_format`, `format_json_body`) and `src/lib/httpMessageAssist.ts` (completions
//! and bracket folding).
//!
//! The CodeMirror pieces become data. [`tokenize`] gives byte ranges with an explicit
//! [`TokenKind`], so CodeView can paint them however the highlighter API allows
//! (ARCHITECTURE.md Q2); [`http_completions`] gives the option list for a cursor
//! position; [`bracket_fold`] gives the range a fold hides.
//!
//! ```text
//!   HTTP/1.1 200 OK                 status line (or "GET /path HTTP/1.1" for a request)
//!   Content-Type: application/json  headers
//!                                   blank line
//!   { "ok": true }                  body, coloured as JSON when it looks like JSON
//! ```
//!
//! A document that does not start with a start line is treated as body only.

use super::json_diff::js_pretty;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

// ---------------------------------------------------------------- tokeniser

/// What a stretch of the message is. Text with no kind (plain body text, blanks) is not emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Version,
    Method,
    HeaderName,
    HeaderValue,
    /// What is left of a start line: the path of a request.
    StartText,
    StatusInfo,
    StatusOk,
    StatusRedirect,
    StatusClientError,
    StatusServerError,
    BodyKey,
    BodyString,
    BodyNumber,
    BodyKeyword,
    BodyPunctuation,
}

/// The theme token a kind is painted with (the HighlightStyle of the TS, by token name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Wire,
    Warn,
    Err,
    Muted,
    Fg,
}

impl TokenKind {
    pub fn tone(self) -> Tone {
        match self {
            // The status line and the header lines are wire; only a failing status stands out.
            TokenKind::Version
            | TokenKind::Method
            | TokenKind::StartText
            | TokenKind::HeaderName
            | TokenKind::HeaderValue
            | TokenKind::StatusInfo
            | TokenKind::StatusOk
            | TokenKind::StatusRedirect => Tone::Wire,
            TokenKind::StatusClientError => Tone::Warn,
            TokenKind::StatusServerError => Tone::Err,
            TokenKind::BodyKey | TokenKind::BodyPunctuation => Tone::Muted,
            TokenKind::BodyString => Tone::Fg,
            TokenKind::BodyNumber | TokenKind::BodyKeyword => Tone::Wire,
        }
    }

    /// Failing statuses are semibold (font weight 600 in the TS).
    pub fn bold(self) -> bool {
        matches!(
            self,
            TokenKind::StatusClientError | TokenKind::StatusServerError
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// Byte range in the text.
    pub range: Range<usize>,
    pub kind: TokenKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Headers,
    Body,
}

// `(?-u:\b)` is JavaScript's ASCII word boundary; `\S` and `\s` stay Unicode as in JS.
static START_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:HTTP/[0-9]|[A-Z]+ \S+ HTTP/[0-9])").unwrap());
static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^HTTP/[0-9](?:\.[0-9])?").unwrap());
static STATUS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[1-5][0-9][0-9](?-u:\b).*").unwrap());
static METHOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z]+(?-u:\b)").unwrap());
static NON_SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\S+").unwrap());
static HEADER_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^:\s]+:").unwrap());
static JSON_STRING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^"(?:[^"\\]|\\.)*""#).unwrap());
static COLON_AHEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*:").unwrap());
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-?[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?(?-u:\b)").unwrap());
static KEYWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:true|false|null)(?-u:\b)").unwrap());
static PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[{}\[\],:]").unwrap());

/// One line being read, as CodeMirror's `StringStream`.
struct Stream<'a> {
    line: &'a str,
    pos: usize,
}

impl Stream<'_> {
    fn rest(&self) -> &str {
        &self.line[self.pos..]
    }
    fn sol(&self) -> bool {
        self.pos == 0
    }
    fn eol(&self) -> bool {
        self.pos >= self.line.len()
    }
    /// Consumes a match of `re` (anchored with `^`) and returns its length.
    fn eat(&mut self, re: &Regex) -> Option<usize> {
        let len = re.find(self.rest())?.end();
        self.pos += len;
        Some(len)
    }
    fn looking_at(&self, re: &Regex) -> bool {
        re.is_match(self.rest())
    }
    fn eat_space(&mut self) -> bool {
        let start = self.pos;
        let trimmed = self.rest().trim_start();
        self.pos = self.line.len() - trimmed.len();
        self.pos > start
    }
    fn next_char(&mut self) {
        if let Some(c) = self.rest().chars().next() {
            self.pos += c.len_utf8();
        }
    }
}

fn status_kind(first_digit: char) -> TokenKind {
    match first_digit {
        '1' => TokenKind::StatusInfo,
        '2' => TokenKind::StatusOk,
        '3' => TokenKind::StatusRedirect,
        '4' => TokenKind::StatusClientError,
        _ => TokenKind::StatusServerError,
    }
}

fn start_line_token(stream: &mut Stream) -> Option<TokenKind> {
    if stream.eat_space() {
        return None;
    }
    if stream.eat(&VERSION).is_some() {
        return Some(TokenKind::Version);
    }
    // Status code and reason phrase are coloured together by the class of the code.
    let first = stream.rest().chars().next().unwrap_or(' ');
    if stream.eat(&STATUS).is_some() {
        return Some(status_kind(first));
    }
    if stream.sol() && stream.eat(&METHOD).is_some() {
        return Some(TokenKind::Method);
    }
    if stream.eat(&NON_SPACE).is_none() {
        stream.next_char();
    }
    Some(TokenKind::StartText)
}

/// JSON-shaped tokens. Anything else (HTML, plain text) simply stays uncoloured.
fn body_token(stream: &mut Stream) -> Option<TokenKind> {
    if stream.eat_space() {
        return None;
    }
    if stream.eat(&JSON_STRING).is_some() {
        // A string followed by a colon is an object key.
        return Some(if stream.looking_at(&COLON_AHEAD) {
            TokenKind::BodyKey
        } else {
            TokenKind::BodyString
        });
    }
    if stream.eat(&NUMBER).is_some() {
        return Some(TokenKind::BodyNumber);
    }
    if stream.eat(&KEYWORD).is_some() {
        return Some(TokenKind::BodyKeyword);
    }
    if stream.eat(&PUNCTUATION).is_some() {
        return Some(TokenKind::BodyPunctuation);
    }
    stream.next_char();
    None
}

/// The lines of a document as CodeMirror splits them (`\r\n`, `\r` or `\n`), as byte ranges
/// without their terminator. A text ending in a line break ends with an empty line.
pub fn split_lines(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                lines.push(start..i);
                start = i + 1;
            }
            b'\r' => {
                lines.push(start..i);
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    lines.push(start..bytes.len());
    lines
}

/// Colours a whole message: the start line, the headers, then the body as JSON-shaped tokens.
/// A text that does not start with a start line is all body. Plain text has no token.
pub fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut phase = Phase::Start;
    for range in split_lines(text) {
        let line = &text[range.clone()];
        // The blank line is what separates the head from the body.
        if line.is_empty() {
            phase = Phase::Body;
            continue;
        }
        let mut stream = Stream { line, pos: 0 };
        while !stream.eol() {
            let start = stream.pos;
            let kind = match phase {
                Phase::Start => {
                    if stream.sol() && !stream.looking_at(&START_LINE) {
                        phase = Phase::Body;
                        body_token(&mut stream)
                    } else {
                        let kind = start_line_token(&mut stream);
                        if stream.eol() {
                            phase = Phase::Headers;
                        }
                        kind
                    }
                }
                // The whole head reads as one block, apart from the body. Lines without a colon stay plain.
                Phase::Headers => {
                    if stream.sol() {
                        if stream.eat(&HEADER_NAME).is_some() {
                            Some(TokenKind::HeaderName)
                        } else {
                            stream.pos = stream.line.len();
                            None
                        }
                    } else {
                        stream.pos = stream.line.len();
                        Some(TokenKind::HeaderValue)
                    }
                }
                Phase::Body => body_token(&mut stream),
            };
            if let Some(kind) = kind {
                tokens.push(Token {
                    range: range.start + start..range.start + stream.pos,
                    kind,
                });
            }
        }
    }
    tokens
}

// ---------------------------------------------------------------- message format

/// What a mock file's text will be treated as when it is served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageFormat {
    /// Starts with a valid status line: status, headers and body all come from the text.
    Http { status: u32 },
    /// Starts with "HTTP/" but the status line cannot be read; served as a plain body.
    Invalid,
    /// Everything is the body.
    Body,
}

/// JavaScript's `Number(text)` for the strings a status field can hold; None for NaN.
fn js_number(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    let radix = |prefix: &[&str], radix: u32| {
        prefix
            .iter()
            .find_map(|p| t.strip_prefix(p))
            .map(|digits| u64::from_str_radix(digits, radix).ok().map(|n| n as f64))
    };
    if let Some(parsed) = radix(&["0x", "0X"], 16)
        .or_else(|| radix(&["0o", "0O"], 8))
        .or_else(|| radix(&["0b", "0B"], 2))
    {
        return parsed;
    }
    if t.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) {
        return t.parse().ok();
    }
    None
}

/// The first blank line of a text: `/\r?\n\r?\n/`, as the byte range it covers.
pub fn blank_line(text: &str) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    (0..b.len()).find_map(|i| {
        let mut at = i;
        if b.get(at) == Some(&b'\r') {
            at += 1;
        }
        if b.get(at) != Some(&b'\n') {
            return None;
        }
        at += 1;
        if b.get(at) == Some(&b'\r') {
            at += 1;
        }
        (b.get(at) == Some(&b'\n')).then_some((i, at + 1))
    })
}

/// Mirrors `parse_http_message` in crates/proxyboy-core/src/rules/mock.rs.
pub fn detect_format(text: &str) -> MessageFormat {
    if !text.starts_with("HTTP/") {
        return MessageFormat::Body;
    }
    let first_line = text.split(['\r', '\n']).next().unwrap_or("");
    let status = first_line.split(' ').nth(1).and_then(js_number);
    match status {
        Some(n) if n.fract() == 0.0 && (100.0..=999.0).contains(&n) => {
            MessageFormat::Http { status: n as u32 }
        }
        _ => MessageFormat::Invalid,
    }
}

/// Pretty-prints the JSON body of a message (or the whole text when it is a plain body).
/// None when the body is not valid JSON.
pub fn format_json_body(text: &str) -> Option<String> {
    let (head, body) = if text.starts_with("HTTP/") {
        let (_, end) = blank_line(text)?;
        text.split_at(end)
    } else {
        ("", text)
    };
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    Some(format!("{head}{}\n", js_pretty(&value)))
}

// ---------------------------------------------------------------- completion data

const STATUSES: &[(u16, &str)] = &[
    (100, "Continue"),
    (101, "Switching Protocols"),
    (102, "Processing"),
    (103, "Early Hints"),
    (200, "OK"),
    (201, "Created"),
    (202, "Accepted"),
    (203, "Non-Authoritative Information"),
    (204, "No Content"),
    (205, "Reset Content"),
    (206, "Partial Content"),
    (207, "Multi-Status"),
    (300, "Multiple Choices"),
    (301, "Moved Permanently"),
    (302, "Found"),
    (303, "See Other"),
    (304, "Not Modified"),
    (305, "Use Proxy"),
    (307, "Temporary Redirect"),
    (308, "Permanent Redirect"),
    (400, "Bad Request"),
    (401, "Unauthorized"),
    (402, "Payment Required"),
    (403, "Forbidden"),
    (404, "Not Found"),
    (405, "Method Not Allowed"),
    (406, "Not Acceptable"),
    (408, "Request Timeout"),
    (409, "Conflict"),
    (410, "Gone"),
    (411, "Length Required"),
    (412, "Precondition Failed"),
    (413, "Content Too Large"),
    (414, "URI Too Long"),
    (415, "Unsupported Media Type"),
    (416, "Range Not Satisfiable"),
    (417, "Expectation Failed"),
    (418, "I'm a teapot"),
    (421, "Misdirected Request"),
    (422, "Unprocessable Content"),
    (423, "Locked"),
    (425, "Too Early"),
    (426, "Upgrade Required"),
    (428, "Precondition Required"),
    (429, "Too Many Requests"),
    (431, "Request Header Fields Too Large"),
    (451, "Unavailable For Legal Reasons"),
    (500, "Internal Server Error"),
    (501, "Not Implemented"),
    (502, "Bad Gateway"),
    (503, "Service Unavailable"),
    (504, "Gateway Timeout"),
    (505, "HTTP Version Not Supported"),
    (507, "Insufficient Storage"),
    (511, "Network Authentication Required"),
];

/// Response headers worth offering, each with values that are common enough to complete.
/// Content-Length, Content-Encoding, Transfer-Encoding and Connection are left out on
/// purpose: the proxy sets those itself when it serves a mocked response.
pub const HEADERS: &[(&str, &[&str])] = &[
    ("Accept-Ranges", &["bytes", "none"]),
    ("Access-Control-Allow-Credentials", &["true"]),
    (
        "Access-Control-Allow-Headers",
        &["*", "Content-Type, Authorization"],
    ),
    (
        "Access-Control-Allow-Methods",
        &["GET, POST, PUT, PATCH, DELETE, OPTIONS", "*"],
    ),
    ("Access-Control-Allow-Origin", &["*"]),
    ("Access-Control-Expose-Headers", &["*"]),
    ("Access-Control-Max-Age", &["600", "86400"]),
    ("Age", &["0"]),
    (
        "Allow",
        &["GET, HEAD", "GET, POST, PUT, PATCH, DELETE, OPTIONS"],
    ),
    (
        "Cache-Control",
        &[
            "no-cache",
            "no-store",
            "max-age=0",
            "max-age=3600",
            "public, max-age=31536000, immutable",
            "private",
            "must-revalidate",
        ],
    ),
    (
        "Content-Disposition",
        &["inline", "attachment", "attachment; filename=\"file.json\""],
    ),
    ("Content-Language", &["en", "fa"]),
    ("Content-Security-Policy", &["default-src 'self'"]),
    (
        "Content-Type",
        &[
            "application/json",
            "application/json; charset=utf-8",
            "text/plain; charset=utf-8",
            "text/html; charset=utf-8",
            "application/xml",
            "application/x-www-form-urlencoded",
            "application/octet-stream",
            "application/javascript",
            "application/pdf",
            "text/css",
            "text/csv",
            "text/event-stream",
            "image/png",
            "image/jpeg",
            "image/webp",
            "image/svg+xml",
            "multipart/form-data",
        ],
    ),
    ("Date", &[]),
    ("ETag", &["\"abc123\"", "W/\"abc123\""]),
    ("Expires", &["0"]),
    ("Last-Modified", &[]),
    ("Link", &[]),
    ("Location", &["/", "https://"]),
    ("Pragma", &["no-cache"]),
    (
        "Referrer-Policy",
        &[
            "no-referrer",
            "same-origin",
            "strict-origin-when-cross-origin",
        ],
    ),
    ("Retry-After", &["1", "30", "120"]),
    ("Server", &[]),
    (
        "Set-Cookie",
        &[
            "name=value; Path=/; HttpOnly",
            "name=value; Path=/; Secure; HttpOnly; SameSite=Lax",
            "name=; Max-Age=0; Path=/",
        ],
    ),
    (
        "Strict-Transport-Security",
        &["max-age=31536000; includeSubDomains"],
    ),
    (
        "Vary",
        &["Accept-Encoding", "Origin", "Accept-Encoding, Origin"],
    ),
    (
        "WWW-Authenticate",
        &["Bearer", "Basic realm=\"Restricted\""],
    ),
    ("X-Content-Type-Options", &["nosniff"]),
    ("X-Frame-Options", &["DENY", "SAMEORIGIN"]),
    ("X-Request-ID", &[]),
    ("X-XSS-Protection", &["0", "1; mode=block"]),
];

/// The values known for a header, by its name in any case.
pub fn header_values(name: &str) -> &'static [&'static str] {
    HEADERS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map_or(&[], |(_, values)| values)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionKind {
    Constant,
    Property,
    Keyword,
    Text,
}

/// What picking an option does to the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Apply {
    /// Insert the label over `from..cursor`.
    Label,
    /// Replace from `from` to the end of the line, so picking "404 Not Found" over
    /// "200 OK" leaves no remainder.
    ReplaceRestOfLine(String),
    /// Insert `Name: ` and, when the header has known values, open the completion again.
    HeaderName { name: String, then_values: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub kind: CompletionKind,
    pub apply: Apply,
}

/// The typed text for which the same option list still holds (CodeMirror's `validFor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidFor {
    /// `^\d{0,3}$`
    Digits,
    /// `^[A-Za-z0-9-]*$`
    HeaderChars,
    /// `^[^\n]*$`
    RestOfLine,
}

impl ValidFor {
    pub fn accepts(self, typed: &str) -> bool {
        match self {
            ValidFor::Digits => typed.len() <= 3 && typed.bytes().all(|b| b.is_ascii_digit()),
            ValidFor::HeaderChars => typed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            ValidFor::RestOfLine => !typed.contains('\n'),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionResult {
    /// Byte offset the options replace from (to the cursor).
    pub from: usize,
    pub options: Vec<Completion>,
    pub valid_for: Option<ValidFor>,
}

pub fn status_options() -> Vec<Completion> {
    STATUSES
        .iter()
        .map(|(code, reason)| {
            let text = format!("{code} {reason}");
            Completion {
                label: text.clone(),
                kind: CompletionKind::Constant,
                apply: Apply::ReplaceRestOfLine(text),
            }
        })
        .collect()
}

pub fn header_options() -> Vec<Completion> {
    HEADERS
        .iter()
        .map(|(name, values)| Completion {
            label: (*name).to_string(),
            kind: CompletionKind::Property,
            apply: Apply::HeaderName {
                name: (*name).to_string(),
                then_values: !values.is_empty(),
            },
        })
        .collect()
}

// ---------------------------------------------------------------- completion source

/// How many lines are looked at to find where the head ends. Real heads are far shorter.
const MAX_HEAD_LINES: usize = 300;

/// True when line `line_number` (1-based) belongs to the status line / headers of a message that has a head at all.
fn in_head(text: &str, lines: &[Range<usize>], line_number: usize) -> bool {
    let first = &text[lines[0].clone()];
    // While the first line is still being typed it is a prefix of "HTTP/"; a file that
    // starts with anything else is a plain body with no head.
    if !first.starts_with("HTTP/") && !"HTTP/".starts_with(first) {
        return false;
    }
    if line_number > MAX_HEAD_LINES {
        return false;
    }
    for n in 2..line_number {
        if text[lines[n - 1].clone()].trim().is_empty() {
            return false;
        }
    }
    true
}

static STATUS_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^HTTP/[0-9](?:\.[0-9])?\s+([0-9]{0,3})$").unwrap());
static HEADER_NAME_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9-]*$").unwrap());
static HEADER_VALUE_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z0-9-]+):[ \t]*(.*)$").unwrap());

/// Completions for the cursor at byte offset `pos` of `text`; `explicit` is true when the
/// user asked for them (Ctrl-Space) rather than typed. None when there is nothing to offer.
pub fn http_completions(text: &str, pos: usize, explicit: bool) -> Option<CompletionResult> {
    let lines = split_lines(text);
    let index = lines.iter().rposition(|l| l.start <= pos)?;
    let line = &lines[index];
    let number = index + 1;
    if !in_head(text, &lines, number) {
        return None;
    }
    let before = &text[line.start..pos.min(line.end)];

    if number == 1 {
        // "HTTP/1.1 4|" → status codes; the typed digits narrow the list.
        if let Some(status) = STATUS_BEFORE.captures(before) {
            let digits = &status[1];
            if digits.is_empty() && !explicit && !before.ends_with(char::is_whitespace) {
                return None;
            }
            return Some(CompletionResult {
                from: pos - digits.len(),
                options: status_options(),
                valid_for: Some(ValidFor::Digits),
            });
        }
        // An empty or half-typed first line → a whole status line.
        if before.len() < "HTTP/1.1".len()
            && "HTTP/1.1".starts_with(before)
            && (!before.is_empty() || explicit)
        {
            return Some(CompletionResult {
                from: line.start,
                options: vec![Completion {
                    label: "HTTP/1.1 200 OK".into(),
                    kind: CompletionKind::Keyword,
                    apply: Apply::ReplaceRestOfLine("HTTP/1.1 200 OK".into()),
                }],
                valid_for: None,
            });
        }
        return None;
    }

    // "Cont|" at the start of a line → header names.
    if HEADER_NAME_BEFORE.is_match(before) || (before.is_empty() && explicit) {
        return Some(CompletionResult {
            from: line.start,
            options: header_options(),
            valid_for: Some(ValidFor::HeaderChars),
        });
    }

    // "Content-Type: app|" → values known for that header.
    if let Some(header) = HEADER_VALUE_BEFORE.captures(before) {
        let values = header_values(&header[1]);
        if values.is_empty() {
            return None;
        }
        return Some(CompletionResult {
            from: pos - header[2].len(),
            options: values
                .iter()
                .map(|v| Completion {
                    label: (*v).to_string(),
                    kind: CompletionKind::Text,
                    apply: Apply::Label,
                })
                .collect(),
            valid_for: Some(ValidFor::RestOfLine),
        });
    }
    None
}

// ---------------------------------------------------------------- folding

/// Scanning further than this for a closing bracket is not worth blocking the editor for.
const MAX_FOLD_SCAN: usize = 2_000_000;

/// Position of the last `{` or `[` on a line that is not closed on that same line.
/// Brackets inside double-quoted strings do not count.
pub fn last_unclosed_opener(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut open: Vec<usize> = Vec::new();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if in_string {
            if ch == b'\\' {
                i += 1;
            } else if ch == b'"' {
                in_string = false;
            }
        } else if ch == b'"' {
            in_string = true;
        } else if ch == b'{' || ch == b'[' {
            open.push(i);
        } else if ch == b'}' || ch == b']' {
            open.pop();
        }
        i += 1;
    }
    open.last().copied()
}

/// Offset of the bracket that closes the one just before `from`, or None if it is never closed.
pub fn find_closing_bracket(doc: &str, from: usize) -> Option<usize> {
    let bytes = doc.as_bytes();
    let limit = bytes.len().min(from.saturating_add(MAX_FOLD_SCAN));
    let mut depth = 1;
    let mut in_string = false;
    let mut escaped = false;
    for (i, &ch) in bytes.iter().enumerate().take(limit).skip(from) {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == b'\\' {
                escaped = true;
            // JSON strings cannot span lines; a stray quote must not swallow the rest of the file.
            } else if ch == b'"' || ch == b'\n' || ch == b'\r' {
                in_string = false;
            }
        } else if ch == b'"' {
            in_string = true;
        } else if ch == b'{' || ch == b'[' {
            depth += 1;
        } else if ch == b'}' || ch == b']' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The range a fold on the line `line_start..line_end` hides: from after its last unclosed
/// `{` or `[` to the matching close. Makes every multi-line block collapsible, like in an
/// IDE; the tokeniser has no syntax tree to fold by, so this matches brackets.
pub fn bracket_fold(doc: &str, line_start: usize, line_end: usize) -> Option<Range<usize>> {
    let opener = last_unclosed_opener(&doc[line_start..line_end])?;
    let from = line_start + opener + 1;
    let to = find_closing_bracket(doc, from)?;
    // Nothing to hide when the block ends on the same line.
    (to > line_end).then_some(from..to)
}

// httpMessageLanguage.ts and httpMessageAssist.ts have no test file; these pin the
// behaviour the code comments describe.
#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(&str, TokenKind)> {
        tokenize(text)
            .into_iter()
            .map(|t| (&text[t.range], t.kind))
            .collect()
    }

    #[test]
    fn colours_a_status_line_headers_and_a_json_body() {
        let text = "HTTP/1.1 404 Not Found\nContent-Type: application/json\n\n{\"a\": [1, true], \"b\": \"x\"}";
        assert_eq!(
            kinds(text),
            vec![
                ("HTTP/1.1", TokenKind::Version),
                ("404 Not Found", TokenKind::StatusClientError),
                ("Content-Type:", TokenKind::HeaderName),
                (" application/json", TokenKind::HeaderValue),
                ("{", TokenKind::BodyPunctuation),
                ("\"a\"", TokenKind::BodyKey),
                (":", TokenKind::BodyPunctuation),
                ("[", TokenKind::BodyPunctuation),
                ("1", TokenKind::BodyNumber),
                (",", TokenKind::BodyPunctuation),
                ("true", TokenKind::BodyKeyword),
                ("]", TokenKind::BodyPunctuation),
                (",", TokenKind::BodyPunctuation),
                ("\"b\"", TokenKind::BodyKey),
                (":", TokenKind::BodyPunctuation),
                ("\"x\"", TokenKind::BodyString),
                ("}", TokenKind::BodyPunctuation),
            ]
        );
    }

    #[test]
    fn colours_a_request_line() {
        assert_eq!(
            kinds("GET /path HTTP/1.1\nHost: a.test"),
            vec![
                ("GET", TokenKind::Method),
                ("/path", TokenKind::StartText),
                ("HTTP/1.1", TokenKind::Version),
                ("Host:", TokenKind::HeaderName),
                (" a.test", TokenKind::HeaderValue)
            ]
        );
    }

    #[test]
    fn a_text_without_a_start_line_is_all_body() {
        // The colon of "Content-Type: x" is body punctuation: nothing here is a header.
        assert_eq!(
            kinds("Content-Type: x\n{\"a\": 1}"),
            vec![
                (":", TokenKind::BodyPunctuation),
                ("{", TokenKind::BodyPunctuation),
                ("\"a\"", TokenKind::BodyKey),
                (":", TokenKind::BodyPunctuation),
                ("1", TokenKind::BodyNumber),
                ("}", TokenKind::BodyPunctuation)
            ]
        );
        // Words of plain text have no token; the number's word boundary is the JS one.
        assert_eq!(kinds("hello 12abc"), vec![]);
        assert_eq!(kinds("1.5e"), vec![("1", TokenKind::BodyNumber)]);
    }

    #[test]
    fn header_lines_without_a_colon_stay_plain_and_status_classes_differ() {
        assert_eq!(
            kinds("HTTP/1.1 200 OK\nnot a header\nA: b"),
            vec![
                ("HTTP/1.1", TokenKind::Version),
                ("200 OK", TokenKind::StatusOk),
                ("A:", TokenKind::HeaderName),
                (" b", TokenKind::HeaderValue)
            ]
        );
        assert_eq!(kinds("HTTP/1.1 503 x")[1].1, TokenKind::StatusServerError);
        assert_eq!(kinds("HTTP/1.1 302 x")[1].1, TokenKind::StatusRedirect);
        assert_eq!(kinds("HTTP/1.1 101 x")[1].1, TokenKind::StatusInfo);
        assert_eq!(TokenKind::StatusClientError.tone(), Tone::Warn);
        assert!(TokenKind::StatusServerError.bold());
        assert!(!TokenKind::StatusOk.bold());
    }

    #[test]
    fn crlf_lines_and_offsets_are_in_bytes() {
        let text = "HTTP/1.1 200 OK\r\nA: é\r\n\r\n\"é\"";
        let tokens = tokenize(text);
        let last = tokens.last().unwrap();
        assert_eq!(
            (&text[last.range.clone()], last.kind),
            ("\"é\"", TokenKind::BodyString)
        );
    }

    #[test]
    fn detects_the_format_the_engine_will_serve() {
        assert_eq!(detect_format("{\"a\":1}"), MessageFormat::Body);
        assert_eq!(
            detect_format("HTTP/1.1 200 OK\nA: b"),
            MessageFormat::Http { status: 200 }
        );
        assert_eq!(detect_format("HTTP/1.1 99 x"), MessageFormat::Invalid);
        assert_eq!(detect_format("HTTP/1.1 1000"), MessageFormat::Invalid);
        assert_eq!(detect_format("HTTP/1.1"), MessageFormat::Invalid);
        assert_eq!(detect_format("HTTP/1.1  200"), MessageFormat::Invalid);
        assert_eq!(detect_format("HTTP/1.1 abc"), MessageFormat::Invalid);
        assert_eq!(
            detect_format("HTTP/1.1 404\r\nA: b"),
            MessageFormat::Http { status: 404 }
        );
    }

    #[test]
    fn formats_the_json_body() {
        assert_eq!(
            format_json_body("{\"a\":[1,2]}"),
            Some("{\n  \"a\": [\n    1,\n    2\n  ]\n}\n".to_string())
        );
        assert_eq!(
            format_json_body("HTTP/1.1 200 OK\nA: b\n\n{\"a\":1}"),
            Some("HTTP/1.1 200 OK\nA: b\n\n{\n  \"a\": 1\n}\n".to_string())
        );
        assert_eq!(format_json_body("HTTP/1.1 200 OK\nA: b"), None);
        assert_eq!(format_json_body("not json"), None);
    }

    fn labels(result: &CompletionResult) -> Vec<&str> {
        result.options.iter().map(|o| o.label.as_str()).collect()
    }

    #[test]
    fn completes_the_status_line() {
        let r = http_completions("", 0, true).unwrap();
        assert_eq!((r.from, labels(&r)), (0, vec!["HTTP/1.1 200 OK"]));
        assert!(http_completions("", 0, false).is_none());
        let r = http_completions("HTT", 3, false).unwrap();
        assert_eq!(labels(&r), vec!["HTTP/1.1 200 OK"]);
        // Statuses after the version; typed digits are replaced by the pick.
        let r = http_completions("HTTP/1.1 4", 10, false).unwrap();
        assert_eq!(r.from, 9);
        assert_eq!(r.options.len(), 55);
        assert_eq!(r.options[0].label, "100 Continue");
        assert_eq!(
            r.options[0].apply,
            Apply::ReplaceRestOfLine("100 Continue".into())
        );
        assert_eq!(r.valid_for, Some(ValidFor::Digits));
        assert!(http_completions("HTTP/1.1 ", 9, false).is_some());
        assert!(http_completions("HTTP/1.1", 8, false).is_none());
        // A body that is not a message has none.
        assert!(http_completions("{\"a\"", 4, true).is_none());
    }

    #[test]
    fn completes_header_names_and_values() {
        let text = "HTTP/1.1 200 OK\nCont";
        let r = http_completions(text, text.len(), false).unwrap();
        assert_eq!(r.from, 16);
        assert_eq!(r.options.len(), HEADERS.len());
        assert_eq!(
            r.options[0].apply,
            Apply::HeaderName {
                name: "Accept-Ranges".into(),
                then_values: true
            }
        );
        assert!(r.options.iter().any(|o| o.label == "Date"
            && o.apply
                == Apply::HeaderName {
                    name: "Date".into(),
                    then_values: false
                }));
        assert!(ValidFor::HeaderChars.accepts("Con-1") && !ValidFor::HeaderChars.accepts("a b"));

        let text = "HTTP/1.1 200 OK\ncontent-type: app";
        let r = http_completions(text, text.len(), false).unwrap();
        assert_eq!(r.from, text.len() - 3);
        assert_eq!(labels(&r)[0], "application/json");
        assert_eq!(r.options[0].kind, CompletionKind::Text);

        // A header with no known values, and a line in the body, offer nothing.
        let text = "HTTP/1.1 200 OK\nServer: ";
        assert!(http_completions(text, text.len(), false).is_none());
        let text = "HTTP/1.1 200 OK\n\nCont";
        assert!(http_completions(text, text.len(), false).is_none());
    }

    #[test]
    fn finds_the_last_unclosed_opener_outside_strings() {
        assert_eq!(last_unclosed_opener("{"), Some(0));
        assert_eq!(last_unclosed_opener("  \"a\": ["), Some(7));
        assert_eq!(last_unclosed_opener("{}"), None);
        assert_eq!(last_unclosed_opener("\"{\": 1"), None);
        assert_eq!(last_unclosed_opener("\"a\\\"[\": {"), Some(8));
        assert_eq!(last_unclosed_opener("[{ \"a\": 1 }"), Some(0));
    }

    #[test]
    fn folds_a_multi_line_block() {
        let doc = "{\n  \"a\": [\n    1\n  ]\n}";
        assert_eq!(bracket_fold(doc, 0, 1), Some(1..doc.len() - 1));
        // "  "a": [" opens a block that closes on line 4.
        assert_eq!(
            bracket_fold(doc, 2, 11),
            Some(10..doc.find("  ]").unwrap() + 2)
        );
        // Nothing to hide when the block closes on its own line, or is never closed.
        assert_eq!(bracket_fold("{ }", 0, 3), None);
        assert_eq!(bracket_fold("{\n  1", 0, 1), None);
        // A quote that is never closed does not swallow the rest of the file.
        assert_eq!(find_closing_bracket("\"oops\n}", 0), Some(6));
    }
}
