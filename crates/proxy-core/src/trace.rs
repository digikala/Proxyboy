//! Trace lines sent by the app being debugged, kept in the same list as the requests
//! around them.
//!
//! An app sends a line to the proxy's own `/trace` page (see the pipeline). The body can be plain text, or JSON with `message`, `level`, `tag` and `data`.

use serde::Serialize;
use serde_json::Value;

/// Largest `/trace` request body that is read.
pub const MAX_TRACE_BODY: usize = 256 * 1024;
const MAX_MESSAGE_CHARS: usize = 20_000;
const MAX_TAG_CHARS: usize = 64;

/// What to send, said in the reply to a trace line that carries nothing.
pub const USAGE: &str = "Send the trace line as the request body: plain text, or JSON like {\"message\":\"cart loaded\",\"level\":\"info\",\"tag\":\"cart\",\"data\":{}}";

/// Ordered from least to most serious, so levels can be compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TraceLevel {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl TraceLevel {
    /// Reads the names loggers commonly use. Anything unknown counts as info.
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "debug" | "trace" | "verbose" => Self::Debug,
            "warn" | "warning" => Self::Warn,
            "error" | "fatal" => Self::Error,
            _ => Self::Info,
        }
    }
}

/// One trace line. The serde shape is part of the contract with the UI (`src/lib/types.ts`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceLine {
    /// From the same sequence as flow ids, so the two sort into arrival order together.
    pub id: u64,
    /// When the line reached the proxy, in epoch milliseconds.
    pub time: u64,
    pub level: TraceLevel,
    /// A short label the sender chose to group its lines, such as a feature name.
    pub tag: Option<String>,
    pub message: String,
    /// Structured values sent along with the message.
    pub data: Option<Value>,
    pub client: String,
    pub client_addr: String,
}

/// A trace line as it arrived, before the store has given it an id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewTraceLine {
    pub level: TraceLevel,
    pub tag: Option<String>,
    pub message: String,
    pub data: Option<Value>,
}

/// Reads a trace line from the query string and body of a `/trace` request.
///
/// The body wins over the query string. A JSON object with a `message` is taken apart:
/// `level`, `tag` and `data` are read from it, and without `data` its other fields become
/// the data. Other JSON objects and arrays are kept whole as the data. Anything else is
/// the message as text.
pub fn parse(query: Option<&str>, body: &[u8]) -> Result<NewTraceLine, String> {
    let mut line = NewTraceLine::default();
    let mut level = None;
    for (key, value) in form_urlencoded::parse(query.unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "message" => line.message = value.into_owned(),
            "level" => level = Some(value.into_owned()),
            "tag" => line.tag = Some(value.into_owned()),
            _ => {}
        }
    }

    let text = String::from_utf8_lossy(body);
    let text = text.trim();
    if !text.is_empty() {
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(mut fields)) if fields.contains_key("message") => {
                line.message = match fields.remove("message") {
                    Some(Value::String(message)) => message,
                    Some(other) => other.to_string(),
                    None => String::new(),
                };
                if let Some(value) = fields.remove("level") {
                    level = Some(plain_text(value));
                }
                if let Some(value) = fields.remove("tag") {
                    line.tag = Some(plain_text(value));
                }
                line.data = match fields.remove("data") {
                    Some(Value::Null) | None => (!fields.is_empty()).then(|| Value::Object(fields)),
                    Some(data) => Some(data),
                };
            }
            Ok(value @ (Value::Object(_) | Value::Array(_))) => {
                line.message = value.to_string();
                line.data = Some(value);
            }
            Ok(Value::String(message)) => line.message = message,
            _ => line.message = text.to_string(),
        }
    }

    line.level = level.as_deref().map(TraceLevel::parse).unwrap_or_default();
    line.tag = line
        .tag
        .map(|tag| tag.trim().chars().take(MAX_TAG_CHARS).collect::<String>())
        .filter(|tag| !tag.is_empty());
    if line.message.trim().is_empty() && line.data.is_none() {
        return Err(USAGE.to_string());
    }
    if let Some((cut, _)) = line.message.char_indices().nth(MAX_MESSAGE_CHARS) {
        let dropped = line.message[cut..].chars().count();
        line.message.truncate(cut);
        line.message
            .push_str(&format!("\n… ({dropped} more characters not shown)"));
    }
    Ok(line)
}

/// A JSON value as the text a person would write for it: strings without their quotes.
fn plain_text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_text_is_the_message() {
        let line = parse(None, b"feature flag is on\n").unwrap();
        assert_eq!(
            line,
            NewTraceLine {
                message: "feature flag is on".into(),
                ..NewTraceLine::default()
            }
        );
    }

    #[test]
    fn json_with_a_message_is_taken_apart() {
        let line = parse(
            None,
            br#"{"message":"cart loaded","level":"warning","tag":" cart ","data":{"items":3}}"#,
        )
        .unwrap();
        assert_eq!(line.message, "cart loaded");
        assert_eq!(line.level, TraceLevel::Warn);
        assert_eq!(line.tag.as_deref(), Some("cart"));
        assert_eq!(line.data, Some(json!({ "items": 3 })));
    }

    #[test]
    fn fields_beside_the_message_become_the_data() {
        let line = parse(None, br#"{"message":"flag","enabled":true,"variant":"b"}"#).unwrap();
        assert_eq!(line.message, "flag");
        assert_eq!(line.data, Some(json!({ "enabled": true, "variant": "b" })));

        let bare = parse(None, br#"{"message":"flag","level":"debug"}"#).unwrap();
        assert_eq!(bare.data, None);
        assert_eq!(bare.level, TraceLevel::Debug);
    }

    #[test]
    fn other_json_is_kept_whole_as_data() {
        let line = parse(None, br#"{"enabled":true}"#).unwrap();
        assert_eq!(line.message, r#"{"enabled":true}"#);
        assert_eq!(line.data, Some(json!({ "enabled": true })));

        assert_eq!(parse(None, b"[1,2]").unwrap().data, Some(json!([1, 2])));
        // Bare values are just text.
        let number = parse(None, b"42").unwrap();
        assert_eq!((number.message.as_str(), number.data), ("42", None));
        assert_eq!(parse(None, br#""quoted""#).unwrap().message, "quoted");
    }

    #[test]
    fn the_query_string_fills_in_what_the_body_leaves_out() {
        let line = parse(Some("level=error&tag=checkout"), b"payment failed").unwrap();
        assert_eq!(
            (line.message.as_str(), line.level, line.tag.as_deref()),
            ("payment failed", TraceLevel::Error, Some("checkout"))
        );

        let from_query = parse(Some("message=hello%20there&level=debug"), b"").unwrap();
        assert_eq!(
            (from_query.message.as_str(), from_query.level),
            ("hello there", TraceLevel::Debug)
        );

        let body_wins = parse(
            Some("level=debug&tag=a"),
            br#"{"message":"m","level":"error","tag":"b"}"#,
        )
        .unwrap();
        assert_eq!(
            (body_wins.level, body_wins.tag.as_deref()),
            (TraceLevel::Error, Some("b"))
        );
    }

    #[test]
    fn an_empty_line_is_refused_with_the_usage() {
        assert_eq!(parse(None, b"  \n").unwrap_err(), USAGE);
        assert_eq!(parse(Some("level=warn"), b"").unwrap_err(), USAGE);
        assert_eq!(parse(None, br#"{"message":""}"#).unwrap_err(), USAGE);
    }

    #[test]
    fn unknown_levels_count_as_info_and_long_values_are_cut() {
        assert_eq!(TraceLevel::parse("LOG"), TraceLevel::Info);
        assert_eq!(TraceLevel::parse(" Error "), TraceLevel::Error);

        let long = "x".repeat(MAX_MESSAGE_CHARS + 5);
        let line = parse(Some(&format!("tag={}", "t".repeat(100))), long.as_bytes()).unwrap();
        assert!(line.message.ends_with("(5 more characters not shown)"));
        assert_eq!(line.tag.unwrap().len(), MAX_TAG_CHARS);
    }
}
