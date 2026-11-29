//! Port of `src/features/trace/copy.ts`. `copyText` itself touches the clipboard and the
//! toast, so it is the view's job (gpui `ClipboardItem` and the Ui model); what is pure
//! stays here: the toast words and the text of a whole trace line.

use super::json_diff::js_pretty;
use proxyboy_core::TraceLine;

/// The toast after a successful copy: `Trace line copied`.
pub fn copied_message(what: &str) -> String {
    format!("{what} copied")
}

/// The toast when the clipboard refused.
pub const COPY_FAILED: &str = "Could not copy to the clipboard";

/// The whole line, as the engine has it.
pub fn line_json(line: &TraceLine) -> String {
    js_pretty(&serde_json::to_value(line).unwrap_or(serde_json::Value::Null))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::TraceLevel;
    use serde_json::json;

    #[test]
    fn line_json_is_the_engines_shape_pretty_printed() {
        let line = TraceLine {
            id: 4,
            time: 1000,
            level: TraceLevel::Warn,
            tag: None,
            message: "hi".into(),
            data: Some(json!({"n": 1.0})),
            client: "app".into(),
            client_addr: "127.0.0.1:5".into(),
        };
        assert_eq!(
            line_json(&line),
            "{\n  \"id\": 4,\n  \"time\": 1000,\n  \"level\": \"warn\",\n  \"tag\": null,\n  \"message\": \"hi\",\n  \"data\": {\n    \"n\": 1\n  },\n  \"client\": \"app\",\n  \"clientAddr\": \"127.0.0.1:5\"\n}"
        );
        assert_eq!(copied_message("Trace line"), "Trace line copied");
    }
}
