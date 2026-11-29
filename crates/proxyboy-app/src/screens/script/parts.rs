//! The small rules of `src/features/scripting/ScriptingScreen.tsx` and `ScriptConsole.tsx`
//! that decide a string: what makes a script savable, when it runs as the list says it,
//! which functions the editor's header names, and where a console line came from.

use proxyboy_core::rules::ScriptRule;
use proxyboy_core::script::{Phase, ScriptLogEntry};

/// `validate`: why the script cannot be saved as it is, in a sentence for a toast.
pub fn validate(rule: &ScriptRule) -> Option<String> {
    if rule.matcher.url.trim().is_empty() {
        return Some("Enter the URL this script should match".into());
    }
    if !rule.run_on_request && !rule.run_on_response && !rule.answer_without_server {
        return Some("Tick Request, Response or Answer without the server".into());
    }
    None
}

/// Without the server there is nothing to answer but the script, so its response function
/// always runs.
pub fn runs_on_response(rule: &ScriptRule) -> bool {
    rule.run_on_response || rule.answer_without_server
}

/// When the rule runs, as the list says it: "response", "request and response", "no
/// server".
pub fn when(rule: &ScriptRule) -> &'static str {
    if rule.answer_without_server {
        return if rule.run_on_request {
            "request · no server"
        } else {
            "no server"
        };
    }
    match (rule.run_on_request, rule.run_on_response) {
        (true, true) => "request and response",
        (true, false) => "request",
        (false, true) => "response",
        (false, false) => "nothing ticked",
    }
}

/// The functions the editor's header names: "onRequest · onResponse", or the line for none.
pub fn functions(rule: &ScriptRule) -> String {
    let names: Vec<&str> = [
        rule.run_on_request.then_some("onRequest"),
        runs_on_response(rule).then_some("onResponse"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if names.is_empty() {
        "runs no function".into()
    } else {
        names.join(" · ")
    }
}

fn phase_word(phase: Phase) -> &'static str {
    match phase {
        Phase::Request => "request",
        Phase::Response => "response",
    }
}

/// `origin`: where a line came from. The engine records the phase and the URL of the flow,
/// not its id; a full URL shows as its path and query, anything else as it came.
pub fn origin(entry: &ScriptLogEntry) -> String {
    let path = match url::Url::parse(&entry.url) {
        Ok(url) => {
            // `URL.search` is empty for a bare "?".
            let search = url
                .query()
                .filter(|query| !query.is_empty())
                .map(|query| format!("?{query}"))
                .unwrap_or_default();
            format!("{}{search}", url.path())
        }
        Err(_) => entry.url.clone(),
    };
    format!("{} {path}", phase_word(entry.phase))
}

/// The origin's tooltip: `onRequest · https://…`.
pub fn origin_title(entry: &ScriptLogEntry) -> String {
    let function = match entry.phase {
        Phase::Request => "onRequest",
        Phase::Response => "onResponse",
    };
    format!("{function} · {}", entry.url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_logic::drafts::new_script_rule;

    fn rule(request: bool, response: bool, no_server: bool) -> ScriptRule {
        ScriptRule {
            run_on_request: request,
            run_on_response: response,
            answer_without_server: no_server,
            ..new_script_rule("s".into())
        }
    }

    fn entry(phase: Phase, url: &str) -> ScriptLogEntry {
        ScriptLogEntry {
            seq: 1,
            time: 0,
            level: "log".into(),
            rule_id: "s".into(),
            rule_name: String::new(),
            phase,
            url: url.into(),
            message: String::new(),
        }
    }

    #[test]
    fn a_script_needs_a_url_and_something_to_run_on() {
        let mut script = rule(false, false, false);
        script.matcher.url = "  ".into();
        assert_eq!(
            validate(&script).as_deref(),
            Some("Enter the URL this script should match")
        );
        script.matcher.url = "*://api.test/*".into();
        assert_eq!(
            validate(&script).as_deref(),
            Some("Tick Request, Response or Answer without the server")
        );
        script.answer_without_server = true;
        assert_eq!(validate(&script), None);
    }

    #[test]
    fn the_list_says_when_it_runs() {
        assert_eq!(when(&rule(true, true, false)), "request and response");
        assert_eq!(when(&rule(true, false, false)), "request");
        assert_eq!(when(&rule(false, true, false)), "response");
        assert_eq!(when(&rule(false, false, false)), "nothing ticked");
        assert_eq!(when(&rule(true, false, true)), "request · no server");
        assert_eq!(when(&rule(false, true, true)), "no server");
    }

    #[test]
    fn without_the_server_the_response_function_runs() {
        assert_eq!(
            functions(&rule(true, true, false)),
            "onRequest · onResponse"
        );
        assert_eq!(functions(&rule(false, false, true)), "onResponse");
        assert_eq!(functions(&rule(true, false, false)), "onRequest");
        assert_eq!(functions(&rule(false, false, false)), "runs no function");
    }

    #[test]
    fn a_line_comes_from_its_phase_and_path() {
        assert_eq!(
            origin(&entry(Phase::Request, "https://api.test/v1/users?page=2")),
            "request /v1/users?page=2"
        );
        assert_eq!(
            origin(&entry(Phase::Response, "http://api.test/a?")),
            "response /a"
        );
        assert_eq!(
            origin(&entry(Phase::Response, "*://api.test/*")),
            "response *://api.test/*"
        );
        assert_eq!(
            origin_title(&entry(Phase::Response, "https://api.test/a")),
            "onResponse · https://api.test/a"
        );
    }
}
