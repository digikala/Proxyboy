//! What the Store panel of the Scripting screen shows of the script store, shared by the
//! window and the terminal UI: a value on one line, how long ago a key was written and
//! when it expires, the count, and reading an edited value back. New in 0.1.1; there is
//! no TypeScript original. Pure.

use serde_json::Value;

/// How long a value may be in the panel's value column, in characters, before it is
/// clipped. The column clips it further to its width.
pub const VALUE_CHARS: usize = 200;

/// `value` as compact JSON on one line, cut to `max` characters with `…` as the last.
pub fn short_value(value: &Value, max: usize) -> String {
    let text = value.to_string();
    if text.chars().count() <= max {
        return text;
    }
    let mut short: String = text.chars().take(max.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// "12 keys", "1 key".
pub fn key_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "key" } else { "keys" })
}

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// A span in the largest whole unit: "3 min", "2 h", "5 d". Under a minute is `None`.
fn span(ms: u64) -> Option<String> {
    if ms < MINUTE {
        None
    } else if ms < HOUR {
        Some(format!("{} min", ms / MINUTE))
    } else if ms < DAY {
        Some(format!("{} h", ms / HOUR))
    } else {
        Some(format!("{} d", ms / DAY))
    }
}

/// When a key was last written, from `now` (both in ms since the epoch): "just now",
/// "3 min ago", "2 h ago", "5 d ago".
pub fn updated_ago(updated: u64, now: u64) -> String {
    match span(now.saturating_sub(updated)) {
        None => "just now".into(),
        Some(span) => format!("{span} ago"),
    }
}

/// When a key expires, from `now`: "in 3 min", "in 2 h", "in <1 min"; "expired" once
/// past; empty for a key that does not.
pub fn expires_in(expires: Option<u64>, now: u64) -> String {
    let Some(expires) = expires else {
        return String::new();
    };
    if expires <= now {
        return "expired".into();
    }
    match span(expires - now) {
        None => "in <1 min".into(),
        Some(span) => format!("in {span}"),
    }
}

/// A value as the editor shows it: pretty JSON.
pub fn edit_text(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// An edited value read back, or why it is not one.
pub fn parse_value(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|err| format!("Not JSON: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_value_is_compact_json_on_one_line() {
        assert_eq!(
            short_value(&json!({"a": [1, 2], "b": "x\ny"}), 100),
            r#"{"a":[1,2],"b":"x\ny"}"#
        );
        assert_eq!(short_value(&json!("token"), 100), r#""token""#);
        assert_eq!(short_value(&json!(null), 100), "null");
    }

    #[test]
    fn a_long_value_is_cut_with_an_ellipsis() {
        let cut = short_value(&json!("abcdefghij"), 6);
        assert_eq!(cut, "\"abcd…");
        assert_eq!(cut.chars().count(), 6);
        assert_eq!(short_value(&json!("ab"), 4), "\"ab\"");
        // Characters, not bytes.
        assert_eq!(short_value(&json!("ééééé"), 4), "\"éé…");
    }

    #[test]
    fn counts_keys() {
        assert_eq!(key_count(0), "0 keys");
        assert_eq!(key_count(1), "1 key");
        assert_eq!(key_count(12), "12 keys");
    }

    #[test]
    fn updated_in_the_largest_whole_unit() {
        let now = 10 * DAY;
        assert_eq!(updated_ago(now, now), "just now");
        assert_eq!(updated_ago(now - 59_999, now), "just now");
        assert_eq!(updated_ago(now - MINUTE, now), "1 min ago");
        assert_eq!(updated_ago(now - 59 * MINUTE, now), "59 min ago");
        assert_eq!(updated_ago(now - 3 * HOUR - 5, now), "3 h ago");
        assert_eq!(updated_ago(now - 2 * DAY, now), "2 d ago");
        // A clock that went back is "just now", not a panic.
        assert_eq!(updated_ago(now + 5_000, now), "just now");
    }

    #[test]
    fn expires_ahead_past_or_never() {
        let now = 10 * DAY;
        assert_eq!(expires_in(None, now), "");
        assert_eq!(expires_in(Some(now + 30_000), now), "in <1 min");
        assert_eq!(expires_in(Some(now + 60 * MINUTE), now), "in 1 h");
        assert_eq!(expires_in(Some(now + 90 * MINUTE), now), "in 1 h");
        assert_eq!(expires_in(Some(now + 3 * DAY), now), "in 3 d");
        assert_eq!(expires_in(Some(now), now), "expired");
    }

    #[test]
    fn an_edited_value_is_read_back_or_says_why_not() {
        assert_eq!(parse_value(" {\"a\": 1} "), Ok(json!({"a": 1})));
        assert_eq!(parse_value("42"), Ok(json!(42)));
        let err = parse_value("{a: 1}").unwrap_err();
        assert!(err.starts_with("Not JSON: "), "{err}");
        assert!(parse_value("").unwrap_err().starts_with("Not JSON: "));
        assert_eq!(edit_text(&json!({"a": 1})), "{\n  \"a\": 1\n}");
    }
}
