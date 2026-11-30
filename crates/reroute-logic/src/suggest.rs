//! What the command bar offers while a URL is being typed, worked out from the captured
//! flows. Ported from src/lib/commandSuggest.ts (and its tests). Pure.
//!
//! `typed` offsets are byte offsets into `label` (the TypeScript counted UTF-16 units; the
//! two agree for the ASCII hosts and paths flows carry).

use std::collections::HashMap;

use reroute_core::{FlowSummary, KvEntry};

use reroute_core::rules::matcher::MatchMode;

use super::filters::matches_url;
use super::store_parts::short_value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlSuggestion {
    /// The method of the flows it stands for, or `ANY` for the "everything below" row.
    pub method: String,
    /// Host and path without scheme or query, as listed: `api.shop.test/v1/promotions/banner`.
    /// Ends in `*` on the "everything below" row.
    pub label: String,
    /// Where the typed text sits in `label`, to draw it bold: start and end offsets, or None
    /// when it is not there as such.
    pub typed: Option<(usize, usize)>,
    /// The pattern that goes into the field when the row is accepted.
    pub pattern: String,
    /// How many captured flows it stands for.
    pub count: usize,
    /// True on the one row that takes everything that starts with the typed text.
    pub below: bool,
}

/// The default `limit` of `suggest_urls`.
pub const DEFAULT_LIMIT: usize = 6;

/// `typed` without a leading `scheme://` (`/^[a-z*][a-z0-9+.*-]*:\/\//i`).
fn strip_scheme(typed: &str) -> &str {
    let mut chars = typed.char_indices();
    match chars.next() {
        Some((_, c)) if c.is_ascii_alphabetic() || c == '*' => {}
        _ => return typed,
    }
    for (i, c) in chars {
        if c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '*' | '-') {
            continue;
        }
        // The class has no `:`, so the scheme ends at the first character outside it.
        return if typed[i..].starts_with("://") {
            &typed[i + 3..]
        } else {
            typed
        };
    }
    typed
}

struct Group<'a> {
    method: &'a str,
    label: String,
    count: usize,
    newest: &'a FlowSummary,
}

/// Endpoints among the captured flows that contain the typed text: distinct method, host
/// and path (query left out), most frequent first, at most `limit` of them, followed by one
/// "everything below" row when the typed text is not empty.
pub fn suggest_urls(flows: &[FlowSummary], typed: &str, limit: usize) -> Vec<UrlSuggestion> {
    // The scheme and a trailing star say how the rule will be written, not what to look for in the list.
    let bare = strip_scheme(typed).trim_end_matches('*');
    let needle = bare.to_lowercase();

    let mut groups: Vec<Group> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for flow in flows {
        let pathname = flow.path.split('?').next().unwrap_or("");
        let label = format!("{}{}", flow.host, pathname);
        let key = format!("{} {}", flow.method, label);
        match index.get(&key) {
            None => {
                index.insert(key, groups.len());
                groups.push(Group {
                    method: &flow.method,
                    label,
                    count: 1,
                    newest: flow,
                });
            }
            Some(&i) => {
                let group = &mut groups[i];
                group.count += 1;
                if flow.id > group.newest.id {
                    group.newest = flow;
                }
            }
        }
    }

    let mut kept: Vec<&Group> = groups
        .iter()
        .filter(|g| g.label.to_lowercase().contains(&needle))
        .collect();
    // Most frequent first, then label, then method (UTF-16 order in the TS; same for ASCII).
    kept.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| a.method.cmp(b.method))
    });
    let mut rows: Vec<UrlSuggestion> = kept
        .into_iter()
        .take(limit)
        .map(|g| {
            let start = g.label.to_lowercase().find(&needle).unwrap_or(0);
            UrlSuggestion {
                method: g.method.to_string(),
                label: g.label.clone(),
                typed: if needle.is_empty() {
                    None
                } else {
                    Some((start, start + needle.len()))
                },
                pattern: format!("{}://{}*", g.newest.scheme, g.label),
                count: g.count,
                below: false,
            }
        })
        .collect();

    if !needle.is_empty() {
        let pattern = format!("{}*", typed.trim_end_matches('*'));
        let count = count_matching(flows, &pattern, None);
        if count > 0 {
            rows.push(UrlSuggestion {
                method: "ANY".into(),
                label: format!("{bare}*"),
                typed: Some((0, bare.len())),
                pattern,
                count,
                below: true,
            });
        }
    }
    rows
}

/// How many captured flows a rule with this pattern would match, in wildcard mode, as the
/// engine would (`matches_url`, src/lib/filters.ts). `method` None or `ANY` matches every method.
pub fn count_matching(flows: &[FlowSummary], pattern: &str, method: Option<&str>) -> usize {
    if pattern.is_empty() {
        return 0;
    }
    let wanted = method.unwrap_or("").to_uppercase();
    let any_method = wanted.is_empty() || wanted == "ANY";
    flows
        .iter()
        .filter(|f| {
            (any_method || f.method.to_uppercase() == wanted)
                && matches_url(pattern, MatchMode::Wildcard, false, &f.url)
        })
        .count()
}

/// A key of the script store offered for `store <key>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySuggestion {
    pub key: String,
    /// The value on one line, shortened (`store_parts::short_value`).
    pub value: String,
    /// Where the typed text sits in `key`, to draw it bold: start and end byte offsets, or
    /// None when nothing is typed or it cannot be marked as such.
    pub typed: Option<(usize, usize)>,
}

/// How long a suggested key's value may be, in characters.
pub const KEY_VALUE_CHARS: usize = 48;

/// Keys of the store that contain the typed text, case-insensitively: those that start
/// with it first, then the rest, each in key order; at most `limit` of them. `entries` are
/// the store's live entries, as `Core::kv_entries("")` lists them.
pub fn suggest_keys(entries: &[KvEntry], typed: &str, limit: usize) -> Vec<KeySuggestion> {
    let needle = typed.trim().to_lowercase();
    let mut kept: Vec<(bool, &KvEntry, Option<usize>)> = entries
        .iter()
        .filter_map(|entry| {
            let lower = entry.key.to_lowercase();
            let at = lower.find(&needle)?;
            Some((at == 0, entry, Some(at)))
        })
        .collect();
    kept.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.key.cmp(&b.1.key)));
    kept.into_iter()
        .take(limit)
        .map(|(_, entry, at)| {
            // Lower-casing can change a key's length; then the offsets are not its own.
            let same = entry.key.len() == entry.key.to_lowercase().len();
            let typed = at
                .filter(|_| same && !needle.is_empty())
                .map(|at| (at, at + needle.len()))
                .filter(|(from, to)| {
                    entry.key.is_char_boundary(*from) && entry.key.is_char_boundary(*to)
                });
            KeySuggestion {
                key: entry.key.clone(),
                value: short_value(&entry.value, KEY_VALUE_CHARS),
                typed,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use reroute_core::flow::{FlowSource, FlowState};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    // The tests run in parallel, so ids come from one atomic counter, as `nextId` did.
    fn flow_with(method: &str, url: &str, id: Option<u64>) -> FlowSummary {
        let (scheme, rest) = url.split_once("://").unwrap();
        let (host, tail) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        FlowSummary {
            id: id.unwrap_or_else(|| NEXT_ID.fetch_add(1, Ordering::SeqCst)),
            method: method.into(),
            url: url.into(),
            scheme: scheme.into(),
            host: host.into(),
            path: tail.into(),
            client: "test".into(),
            client_addr: "127.0.0.1".into(),
            status: Some(200),
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: Some(10),
            request_size: 0,
            response_size: Some(0),
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: vec![],
            is_websocket: false,
            error: None,
        }
    }
    fn flow(method: &str, url: &str) -> FlowSummary {
        flow_with(method, url, None)
    }
    fn get(url: &str) -> FlowSummary {
        flow("GET", url)
    }
    fn suggest(flows: &[FlowSummary], typed: &str) -> Vec<UrlSuggestion> {
        suggest_urls(flows, typed, DEFAULT_LIMIT)
    }

    #[test]
    fn groups_flows_by_method_host_and_path_and_ignores_the_query_string() {
        let rows = suggest(
            &[
                get("https://api.shop.test/v1/a?x=1"),
                get("https://api.shop.test/v1/a?x=2"),
                flow("POST", "https://api.shop.test/v1/a"),
            ],
            "",
        );
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.method.as_str(), r.label.as_str(), r.count))
            .collect();
        assert_eq!(
            got,
            [
                ("GET", "api.shop.test/v1/a", 2),
                ("POST", "api.shop.test/v1/a", 1)
            ]
        );
        assert!(rows.iter().all(|r| !r.below));
    }

    #[test]
    fn puts_the_most_frequent_first_and_breaks_ties_by_label_then_method() {
        let rows = suggest(
            &[
                get("https://b.test/x"),
                get("https://a.test/x"),
                flow("POST", "https://a.test/x"),
                get("https://c.test/x"),
                get("https://c.test/x"),
            ],
            "",
        );
        let got: Vec<_> = rows
            .iter()
            .map(|r| format!("{} {}", r.method, r.label))
            .collect();
        assert_eq!(
            got,
            [
                "GET c.test/x",
                "GET a.test/x",
                "POST a.test/x",
                "GET b.test/x"
            ]
        );
    }

    #[test]
    fn returns_at_most_limit_groups_and_the_below_row_comes_on_top_of_that() {
        let flows: Vec<_> = ["a", "b", "c", "d"]
            .iter()
            .map(|p| get(&format!("https://api.test/{p}")))
            .collect();
        assert_eq!(suggest_urls(&flows, "", 2).len(), 2);
        let rows = suggest_urls(&flows, "api.test", 2);
        assert_eq!(rows.len(), 3);
        assert!(rows[2].below);
        assert_eq!(suggest(&flows, "").len(), 4);
    }

    #[test]
    fn keeps_groups_containing_the_typed_text_case_insensitively_and_reports_where_it_sits() {
        let rows = suggest(
            &[
                get("https://api.shop.test/v1/promotions/banner"),
                get("https://api.shop.test/v1/cart"),
            ],
            "API.shop.test/v1/PROM",
        );
        let groups: Vec<_> = rows.iter().filter(|r| !r.below).collect();
        assert_eq!(
            groups.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            ["api.shop.test/v1/promotions/banner"]
        );
        assert_eq!(groups[0].typed, Some((0, "api.shop.test/v1/prom".len())));
        let mid = suggest(&[get("https://api.shop.test/v1/cart")], "v1")
            .into_iter()
            .find(|r| !r.below)
            .unwrap();
        assert_eq!(mid.typed, Some((14, 16)));
    }

    #[test]
    fn has_no_typed_range_when_nothing_is_typed() {
        let rows = suggest(&[get("https://a.test/x")], "");
        assert_eq!(rows[0].typed, None);
    }

    #[test]
    fn ignores_a_scheme_and_a_trailing_star_in_the_typed_text() {
        let flows = [get("https://api.shop.test/v1/cart")];
        for typed in [
            "https://api.shop",
            "http://api.shop",
            "*://api.shop",
            "api.shop*",
            "https://api.shop*",
        ] {
            let group = suggest(&flows, typed)
                .into_iter()
                .find(|r| !r.below)
                .unwrap_or_else(|| panic!("{typed}"));
            assert_eq!(group.label, "api.shop.test/v1/cart", "{typed}");
            assert_eq!(group.typed, Some((0, 8)), "{typed}");
        }
    }

    #[test]
    fn builds_the_pattern_from_the_scheme_of_the_newest_flow_in_the_group() {
        let rows = suggest(
            &[
                get("https://api.test/x?a=1"),
                get("http://api.test/x?a=2"),
                get("https://other.test/x"),
            ],
            "api.test",
        );
        assert_eq!(rows[0].pattern, "http://api.test/x*");
        let older = suggest(
            &[
                flow_with("GET", "http://api.test/y", Some(50)),
                flow_with("GET", "https://api.test/y", Some(10)),
            ],
            "api.test",
        );
        assert_eq!(older[0].pattern, "http://api.test/y*");
    }

    #[test]
    fn adds_an_everything_below_row_with_the_count_of_flows_the_pattern_would_match() {
        let flows = [
            get("https://api.shop.test/v1/promotions/banner"),
            get("http://api.shop.test/v1/promotions/list?a=1"),
            flow("POST", "https://api.shop.test/v1/promo"),
            get("https://api.shop.test/v1/cart"),
        ];
        let rows = suggest(&flows, "api.shop.test/v1/promo");
        let below = rows.last().unwrap();
        assert_eq!(
            below,
            &UrlSuggestion {
                method: "ANY".into(),
                label: "api.shop.test/v1/promo*".into(),
                typed: Some((0, "api.shop.test/v1/promo".len())),
                pattern: "api.shop.test/v1/promo*".into(),
                count: 3,
                below: true
            }
        );
        assert_eq!(rows.iter().filter(|r| r.below).count(), 1);
    }

    #[test]
    fn keeps_the_typed_scheme_in_the_below_pattern_and_puts_exactly_one_star_at_the_end() {
        let flows = [
            get("https://api.shop.test/v1/a"),
            get("http://api.shop.test/v1/b"),
        ];
        let https = suggest(&flows, "https://api.shop.test/v1/").pop().unwrap();
        assert_eq!(https.pattern, "https://api.shop.test/v1/*");
        assert_eq!(https.label, "api.shop.test/v1/*");
        assert_eq!(https.count, 1);
        let starred = suggest(&flows, "*://api.shop.test/v1/**").pop().unwrap();
        assert_eq!(starred.pattern, "*://api.shop.test/v1/*");
        assert_eq!(starred.label, "api.shop.test/v1/*");
        assert_eq!(starred.typed, Some((0, "api.shop.test/v1/".len())));
        assert_eq!(starred.count, 2);
    }

    #[test]
    fn leaves_the_below_row_out_when_the_input_is_empty_or_nothing_matches() {
        let flows = [get("https://a.test/x")];
        assert!(!suggest(&flows, "").iter().any(|r| r.below));
        assert!(suggest(&flows, "zzz").is_empty());
        // A bare scheme is still empty text: every group, no below row.
        assert_eq!(
            suggest(&flows, "https://")
                .iter()
                .map(|r| r.below)
                .collect::<Vec<_>>(),
            [false]
        );
    }

    fn count_flows() -> Vec<FlowSummary> {
        vec![
            get("https://api.test/v1/a"),
            get("http://api.test/v1/b"),
            flow("POST", "https://api.test/v1/a"),
            get("https://other.test/v1/a"),
        ]
    }

    #[test]
    fn count_matching_matches_both_schemes_when_the_pattern_has_none() {
        let flows = count_flows();
        assert_eq!(count_matching(&flows, "api.test/v1/*", None), 3);
        assert_eq!(count_matching(&flows, "*://api.test/v1/*", None), 3);
    }

    #[test]
    fn count_matching_respects_a_scheme_in_the_pattern() {
        let flows = count_flows();
        assert_eq!(count_matching(&flows, "https://api.test/v1/*", None), 2);
        assert_eq!(count_matching(&flows, "http://api.test/v1/*", None), 1);
    }

    #[test]
    fn count_matching_filters_by_method_case_insensitively() {
        let flows = count_flows();
        assert_eq!(count_matching(&flows, "api.test/v1/*", Some("POST")), 1);
        assert_eq!(count_matching(&flows, "api.test/v1/*", Some("get")), 2);
    }

    #[test]
    fn count_matching_treats_none_empty_and_any_as_every_method() {
        let flows = count_flows();
        for method in [None, Some(""), Some("ANY"), Some("any")] {
            assert_eq!(count_matching(&flows, "api.test/v1/*", method), 3);
        }
    }

    #[test]
    fn count_matching_matches_nothing_for_an_empty_pattern() {
        assert_eq!(count_matching(&count_flows(), "", None), 0);
    }

    #[test]
    fn count_matching_anchors_a_pattern_without_a_trailing_star() {
        assert_eq!(count_matching(&count_flows(), "api.test/v1/a", None), 2);
    }

    // ---- keys of the store ----

    fn entry(key: &str, value: serde_json::Value) -> KvEntry {
        KvEntry {
            key: key.into(),
            value,
            updated: 0,
            expires: None,
        }
    }

    #[test]
    fn keys_that_start_with_the_text_come_first_then_the_rest_in_key_order() {
        let entries = [
            entry("auth:token", serde_json::json!("abc")),
            entry("hits", serde_json::json!(3)),
            entry("shared.hits", serde_json::json!(1)),
            entry("Hits:today", serde_json::json!({"n": 2})),
        ];
        let rows = suggest_keys(&entries, "hit", 6);
        let keys: Vec<_> = rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["Hits:today", "hits", "shared.hits"]);
        assert_eq!(rows[0].typed, Some((0, 3)));
        assert_eq!(rows[2].typed, Some((7, 10)));
        assert_eq!(rows[0].value, r#"{"n":2}"#);
        assert_eq!(rows[1].value, "3");
    }

    #[test]
    fn nothing_typed_lists_every_key_up_to_the_limit_unmarked() {
        let entries: Vec<_> = (0..10)
            .map(|i| entry(&format!("k{i}"), serde_json::json!(i)))
            .collect();
        let rows = suggest_keys(&entries, "  ", 6);
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].key, "k0");
        assert!(rows.iter().all(|r| r.typed.is_none()));
        assert!(suggest_keys(&entries, "zzz", 6).is_empty());
    }

    #[test]
    fn a_long_value_is_shortened() {
        let long = "x".repeat(200);
        let rows = suggest_keys(&[entry("big", serde_json::json!(long))], "big", 6);
        assert_eq!(rows[0].value.chars().count(), KEY_VALUE_CHARS);
        assert!(rows[0].value.ends_with('…'));
    }
}
