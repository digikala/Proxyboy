//! Completions for the script editors: what a script can name, offered as the user types.
//! Both front ends ask [`complete`] with the text and the cursor, show the items, and
//! insert `insert` over `replace`. The vocabulary is the script API of the README's
//! Scripting section: the two handlers, their arguments, `reroute.store`, `context`,
//! `console`, and the fields of a request and a response.

/// One thing to offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// What the list shows.
    pub label: &'static str,
    /// What goes into the text in place of the word being typed. May run past the label
    /// (a call with its parentheses, a handler with its body).
    pub insert: &'static str,
    /// One line beside the label: the signature or what it is.
    pub detail: &'static str,
}

/// The answer: the byte range of the word to replace and the items, best first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Completion {
    pub replace: std::ops::Range<usize>,
    pub items: Vec<Item>,
}

const fn item(label: &'static str, insert: &'static str, detail: &'static str) -> Item {
    Item {
        label,
        insert,
        detail,
    }
}

/// With nothing before the word: the globals and the two handlers.
const TOP: &[Item] = &[
    item("reroute", "reroute", "the app: reroute.store"),
    item(
        "context",
        "context",
        "clientAddress · scriptName · sharedState",
    ),
    item(
        "request",
        "request",
        "method · scheme · host · port · path · headers · queries · body",
    ),
    item(
        "response",
        "response",
        "statusCode · headers · body · bodyFilePath",
    ),
    item("url", "url", "the request's URL, as a string"),
    item(
        "console",
        "console",
        "log · info · warn · error: to the console under the editor",
    ),
    item(
        "onRequest",
        "async function onRequest(context, url, request) {\n  \n  return request;\n}",
        "runs before the request goes out",
    ),
    item(
        "onResponse",
        "async function onResponse(context, url, request, response) {\n  \n  return response;\n}",
        "runs when the response comes back",
    ),
    item("JSON", "JSON", "parse · stringify"),
];

const REROUTE: &[Item] = &[item(
    "store",
    "store",
    "get · set · update · increment · delete · keys · clear",
)];

const STORE: &[Item] = &[
    item("get", "get(\"\")", "get(key): the value, or undefined"),
    item(
        "set",
        "set(\"\", )",
        "set(key, value, { ttl }): ttl in seconds, optional",
    ),
    item(
        "update",
        "update(\"\", n => n)",
        "update(key, fn): read-modify-write under the lock",
    ),
    item(
        "increment",
        "increment(\"\")",
        "increment(key, by = 1): the new number",
    ),
    item(
        "delete",
        "delete(\"\")",
        "delete(key): true when something was there",
    ),
    item("keys", "keys(\"\")", "keys(prefix = \"\"): sorted"),
    item("clear", "clear()", "clear(): every key"),
];

const CONTEXT: &[Item] = &[
    item("clientAddress", "clientAddress", "the device's IP address"),
    item("scriptName", "scriptName", "this script's name"),
    item(
        "sharedState",
        "sharedState",
        "deprecated: kept in the store under shared. keys; use reroute.store",
    ),
];

const REQUEST: &[Item] = &[
    item("method", "method", "GET, POST, …"),
    item("scheme", "scheme", "http or https"),
    item("host", "host", "the server's name"),
    item("port", "port", "the server's port"),
    item("path", "path", "the path, without the query"),
    item(
        "headers",
        "headers",
        "an object; names are case-insensitive",
    ),
    item("queries", "queries", "the query parameters, an object"),
    item(
        "body",
        "body",
        "JSON and form bodies are objects, other text is a string",
    ),
];

const RESPONSE: &[Item] = &[
    item("statusCode", "statusCode", "the status, a number"),
    item(
        "headers",
        "headers",
        "an object; names are case-insensitive",
    ),
    item(
        "body",
        "body",
        "JSON bodies are objects, other text is a string",
    ),
    item(
        "bodyFilePath",
        "bodyFilePath",
        "answer with this file's bytes instead",
    ),
];

const CONSOLE: &[Item] = &[
    item("log", "log()", "log(…): to the console"),
    item("info", "info()", "info(…)"),
    item("warn", "warn()", "warn(…)"),
    item("error", "error()", "error(…)"),
];

const JSON: &[Item] = &[
    item("parse", "parse()", "parse(text)"),
    item("stringify", "stringify()", "stringify(value)"),
];

/// The completions at `cursor` (a byte offset into `text`, at a char boundary). The word
/// being typed is the identifier characters right before the cursor; what comes before
/// it, a dotted owner such as `reroute.store.`, picks the list. The items are those whose
/// label starts with the word, case-insensitively; an empty word lists everything.
/// No items when the cursor is inside a string or a comment on its line, or when the
/// owner is unknown.
pub fn complete(text: &str, cursor: usize) -> Completion {
    let cursor = cursor.min(text.len());
    let before = &text[..cursor];
    let word_start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_ident(*c))
        .last()
        .map(|(i, _)| i)
        .unwrap_or(cursor);
    let word = &before[word_start..];
    let head = &before[..word_start];
    if in_string_or_comment(head) {
        return Completion::default();
    }
    let owner = owner_of(head);
    // A dot after something that is not a name (`foo().`, `"x".`): nothing to offer.
    if head.ends_with('.') && owner.is_none() {
        return Completion {
            replace: word_start..cursor,
            items: Vec::new(),
        };
    }
    let list: &[Item] = match owner.as_deref() {
        None => TOP,
        Some("reroute") => REROUTE,
        Some("reroute.store") => STORE,
        Some("context") => CONTEXT,
        Some("request") => REQUEST,
        Some("response") => RESPONSE,
        Some("console") => CONSOLE,
        Some("JSON") => JSON,
        Some(_) => &[],
    };
    let lower = word.to_ascii_lowercase();
    let mut items: Vec<Item> = list
        .iter()
        .filter(|it| it.label.to_ascii_lowercase().starts_with(&lower))
        .cloned()
        .collect();
    // A word that is already exactly one item, and nothing else, needs no list.
    if items.len() == 1 && items[0].label == word {
        items.clear();
    }
    Completion {
        replace: word_start..cursor,
        items,
    }
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The dotted name right before a trailing `.`, such as `reroute.store` for `… reroute.store.`.
fn owner_of(head: &str) -> Option<String> {
    let head = head.strip_suffix('.')?;
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_ident(*c) || *c == '.')
        .last()
        .map(|(i, _)| i)?;
    let owner = &head[start..];
    (!owner.is_empty() && !owner.ends_with('.')).then(|| owner.to_string())
}

/// Whether the cursor sits inside a string literal or after `//` on its line, judged
/// from the line's start; good enough for the editor, which is not a parser.
fn in_string_or_comment(head: &str) -> bool {
    let line = head.rsplit('\n').next().unwrap_or(head);
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == '\\' {
                    chars.next();
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' | '`' => quote = Some(c),
                '/' if chars.peek() == Some(&'/') => return true,
                _ => {}
            },
        }
    }
    quote.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(text: &str) -> Vec<&'static str> {
        complete(text, text.len())
            .items
            .iter()
            .map(|i| i.label)
            .collect()
    }

    #[test]
    fn the_store_methods_come_after_reroute_store_dot() {
        assert_eq!(
            labels("  reroute.store."),
            [
                "get",
                "set",
                "update",
                "increment",
                "delete",
                "keys",
                "clear"
            ]
        );
        let c = complete("reroute.store.in", 16);
        assert_eq!(c.replace, 14..16);
        assert_eq!(c.items[0].label, "increment");
        assert_eq!(c.items[0].insert, "increment(\"\")");
    }

    #[test]
    fn owners_pick_their_lists_and_unknown_owners_offer_nothing() {
        assert_eq!(labels("reroute."), ["store"]);
        assert_eq!(labels("context.s"), ["scriptName", "sharedState"]);
        assert_eq!(labels("request.h"), ["host", "headers"]);
        assert_eq!(labels("response.body"), ["body", "bodyFilePath"]);
        assert_eq!(labels("console.")[0], "log");
        assert!(labels("other.").is_empty());
        assert!(labels("request.headers.").is_empty());
        assert!(labels("foo().").is_empty());
        assert!(labels("x = \"a\" + \"b\".").is_empty());
    }

    #[test]
    fn the_top_level_lists_globals_and_handlers_by_prefix() {
        assert_eq!(labels("re"), ["reroute", "request", "response"]);
        assert_eq!(labels("on"), ["onRequest", "onResponse"]);
        assert!(complete("onReq", 5).items[0]
            .insert
            .starts_with("async function onRequest(context, url, request)"));
    }

    #[test]
    fn a_word_that_is_already_the_only_match_needs_no_list() {
        assert!(labels("reroute.store.clear").is_empty());
        assert_eq!(labels("response.body"), ["body", "bodyFilePath"]);
    }

    #[test]
    fn nothing_inside_strings_or_comments() {
        assert!(labels("const a = \"re").is_empty());
        assert!(labels("x = 'reroute.").is_empty());
        assert!(labels("// see reroute.store.").is_empty());
        assert!(!labels("const a = \"done\"; re").is_empty());
        assert!(!labels("// a comment\nre").is_empty());
    }

    #[test]
    fn the_cursor_may_sit_mid_text() {
        let text = "reroute.sto\nreturn request;";
        let c = complete(text, 11);
        assert_eq!(c.replace, 8..11);
        assert_eq!(c.items[0].label, "store");
    }
}
