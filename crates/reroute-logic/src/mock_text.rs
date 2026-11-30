//! The text of a mock file: its head and body. Port of `src/features/mock/mockText.ts`.

use super::drafts::extension_for;
use super::http_message::blank_line;

/// What a new mock's file starts with: a whole message, so the status and headers are in view to change.
pub const NEW_FILE_TEMPLATE: &str = "HTTP/1.1 200 OK\ncontent-type: application/json\n\n{\n  \n}\n";

/// The head of a full message, blank line included; empty for a plain body.
pub fn head_of(text: &str) -> &str {
    if !text.starts_with("HTTP/") {
        return "";
    }
    // A head with no blank line after it is all head: the engine sends no body.
    match blank_line(text) {
        Some((_, end)) => &text[..end],
        None => text,
    }
}

/// What the engine sends as the body.
pub fn body_of(text: &str) -> &str {
    &text[head_of(text).len()..]
}

/// A plain body made a full message: a status line and a content type above it.
pub fn with_head(body: &str) -> String {
    let content_type = if extension_for(body) == "json" {
        "application/json"
    } else {
        "text/plain"
    };
    format!("HTTP/1.1 200 OK\nContent-Type: {content_type}\n\n{body}")
}

/// A full message cut back to its body.
pub fn without_head(text: &str) -> String {
    body_of(text).to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonCheck {
    Ok,
    /// The parser's own message (serde_json's, where the TS shows the engine's `SyntaxError` text).
    Error(String),
}

/// Whether the body parses as JSON, when it is meant to be JSON: the head says so, or
/// it looks like it. None for a body that is something else, or empty.
pub fn json_check(text: &str) -> Option<JsonCheck> {
    let head = head_of(text);
    let body = body_of(text);
    // /^content-type:[^\n]*json/im
    let declared = head.split('\n').any(|line| {
        let lower = line.to_lowercase();
        lower
            .strip_prefix("content-type:")
            .is_some_and(|rest| rest.contains("json"))
    });
    if body.trim().is_empty() || (!declared && extension_for(body) != "json") {
        return None;
    }
    Some(match serde_json::from_str::<serde_json::Value>(body) {
        Ok(_) => JsonCheck::Ok,
        Err(error) => JsonCheck::Error(error.to_string()),
    })
}

/// The last part of a path.
pub fn base_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

// mockText.ts has no test file; these pin its behaviour.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_and_body_split_at_the_blank_line() {
        let text = "HTTP/1.1 200 OK\r\nA: b\r\n\r\n{\"x\":1}";
        assert_eq!(head_of(text), "HTTP/1.1 200 OK\r\nA: b\r\n\r\n");
        assert_eq!(body_of(text), "{\"x\":1}");
        assert_eq!(head_of("{\"x\":1}"), "");
        assert_eq!(body_of("{\"x\":1}"), "{\"x\":1}");
        // No blank line: all head, no body.
        assert_eq!(body_of("HTTP/1.1 204 No Content\nA: b"), "");
    }

    #[test]
    fn the_new_file_template_is_a_whole_message() {
        assert_eq!(
            head_of(NEW_FILE_TEMPLATE),
            "HTTP/1.1 200 OK\ncontent-type: application/json\n\n"
        );
        assert_eq!(body_of(NEW_FILE_TEMPLATE), "{\n  \n}\n");
    }

    #[test]
    fn with_head_picks_a_content_type_from_the_body() {
        assert_eq!(
            with_head("[1]"),
            "HTTP/1.1 200 OK\nContent-Type: application/json\n\n[1]"
        );
        assert_eq!(
            with_head("hi"),
            "HTTP/1.1 200 OK\nContent-Type: text/plain\n\nhi"
        );
        assert_eq!(without_head(&with_head("hi")), "hi");
    }

    #[test]
    fn json_check_reads_declared_or_apparent_json() {
        assert_eq!(json_check("{\"a\":1}"), Some(JsonCheck::Ok));
        assert!(matches!(json_check("{\"a\":"), Some(JsonCheck::Error(_))));
        assert_eq!(json_check("hello"), None);
        assert_eq!(
            json_check("HTTP/1.1 200 OK\nContent-Type: text/plain\n\nhello"),
            None
        );
        assert!(matches!(
            json_check("HTTP/1.1 200 OK\nCONTENT-TYPE: application/problem+json\n\nhello"),
            Some(JsonCheck::Error(_))
        ));
        assert_eq!(
            json_check("HTTP/1.1 200 OK\ncontent-type: application/json\n\n  "),
            None
        );
    }

    #[test]
    fn base_name_is_the_last_part() {
        assert_eq!(base_name("/a/b/c.json"), "c.json");
        assert_eq!(base_name("/a/b//"), "b");
        assert_eq!(base_name(""), "");
    }

    // A Persian product, as a shop's API answers: the letters are several bytes each, so
    // every split below has to land on a character boundary.
    const PERSIAN_JSON: &str =
        "{\"title\":\"گوشی موبایل سامسونگ\",\"price\":\"۱۲۵٬۰۰۰ تومان\",\"note\":\"می\u{200c}خواهم\"}";

    #[test]
    fn a_persian_body_splits_from_its_head() {
        let text = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\n\r\n{PERSIAN_JSON}"
        );
        assert_eq!(
            head_of(&text),
            "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\n\r\n"
        );
        assert_eq!(body_of(&text), PERSIAN_JSON);
        assert_eq!(without_head(&text), PERSIAN_JSON);
        // A body that is Persian from its first letter is all body.
        assert_eq!(head_of("سلام دنیا"), "");
        assert_eq!(body_of("سلام دنیا"), "سلام دنیا");
    }

    #[test]
    fn with_head_reads_a_persian_body_as_json_or_text() {
        assert_eq!(
            with_head(PERSIAN_JSON),
            format!("HTTP/1.1 200 OK\nContent-Type: application/json\n\n{PERSIAN_JSON}")
        );
        assert_eq!(
            with_head("سلام دنیا"),
            "HTTP/1.1 200 OK\nContent-Type: text/plain\n\nسلام دنیا"
        );
        assert_eq!(without_head(&with_head(PERSIAN_JSON)), PERSIAN_JSON);
    }

    #[test]
    fn json_check_reads_persian_json() {
        assert_eq!(json_check(PERSIAN_JSON), Some(JsonCheck::Ok));
        assert_eq!(
            json_check(&format!(
                "HTTP/1.1 200 OK\ncontent-type: application/json\n\n{PERSIAN_JSON}"
            )),
            Some(JsonCheck::Ok)
        );
        // Cut off inside a Persian string: an error, not a panic on a broken character.
        assert!(matches!(
            json_check("{\"title\":\"گوشی موب"),
            Some(JsonCheck::Error(_))
        ));
        assert_eq!(json_check("سلام دنیا"), None);
    }

    #[test]
    fn base_name_keeps_a_persian_file_name() {
        assert_eq!(base_name("/mocks/محصولات/گوشی.json"), "گوشی.json");
        assert_eq!(base_name("/mocks/محصولات/"), "محصولات");
    }
}
