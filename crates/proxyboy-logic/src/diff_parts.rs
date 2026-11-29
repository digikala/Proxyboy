//! The pure parts of the Diff screen: reading each side, naming it, folding unchanged
//! runs, and saying what one difference changed. Port of `src/features/diff/diffParts.ts`.
//!
//! `SideOrigin`, `ComparePart`, `origin_of` and `flow_source` come from
//! `src/store/compare.ts` (the Diff screen's store), because the vitest file tests them
//! here and the screen needs them with the names below.

use super::json_diff::{DiffRow, Difference, DifferenceKind, JsonDiff, Line, LineToken, RowKind};
use super::json_locate::locate_json;
use super::tools::tool_of_tag;
use chrono::{TimeZone, Timelike};
use proxyboy_core::flow::FlowState;
use proxyboy_core::FlowSummary;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComparePart {
    Response,
    Request,
}

/// Where a side's text came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SideOrigin {
    Flow { id: u64, part: ComparePart },
    File { path: String },
    Pasted,
}

/// Reads a side's source as `flowActions.diffSide` and the screen write it:
/// `/^(Request|Response) #(\d+)\b/`, else a file path, else (empty) pasted text.
pub fn origin_of(source: &str) -> SideOrigin {
    for (word, part) in [
        ("Request", ComparePart::Request),
        ("Response", ComparePart::Response),
    ] {
        let Some(rest) = source.strip_prefix(word).and_then(|r| r.strip_prefix(" #")) else {
            continue;
        };
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let boundary = rest[digits..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if digits > 0 && boundary {
            return SideOrigin::Flow {
                id: rest[..digits].parse().unwrap_or(u64::MAX),
                part,
            };
        }
    }
    if source.is_empty() {
        SideOrigin::Pasted
    } else {
        SideOrigin::File {
            path: source.to_string(),
        }
    }
}

/// The source of a side filled from a flow, in the form `origin_of` reads back.
pub fn flow_source(part: ComparePart, id: u64, method: &str, url: &str) -> String {
    format!(
        "{} #{id} · {method} {url}",
        if part == ComparePart::Request {
            "Request"
        } else {
            "Response"
        }
    )
}

#[derive(Clone, Debug, PartialEq)]
pub enum Parsed {
    Empty,
    /// The parser's own message (serde_json's, where the TS shows the engine's `SyntaxError` text).
    Error(String),
    Ok(Value),
}

pub fn parse_side(text: &str) -> Parsed {
    if text.trim().is_empty() {
        return Parsed::Empty;
    }
    match serde_json::from_str(text) {
        Ok(value) => Parsed::Ok(value),
        Err(error) => Parsed::Error(error.to_string()),
    }
}

/// The last part of a path, as a file is usually called.
pub fn base_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// A side in the title: `#187`, a file's name, "pasted text", or "nothing" while empty.
pub fn side_name(origin: &SideOrigin, text: &str) -> String {
    match origin {
        SideOrigin::Flow { id, .. } => format!("#{id}"),
        SideOrigin::File { path } => base_name(path),
        SideOrigin::Pasted => if text.trim().is_empty() {
            "nothing yet"
        } else {
            "pasted text"
        }
        .to_string(),
    }
}

/// A side's column caption: where its text came from, and whether it was edited since.
pub fn side_caption(origin: &SideOrigin, edited: bool) -> String {
    let caption = match origin {
        SideOrigin::Flow { id, part } => format!(
            "#{id} · {}",
            if *part == ComparePart::Request {
                "request"
            } else {
                "answer"
            }
        ),
        SideOrigin::File { path } => format!("file · {}", base_name(path)),
        SideOrigin::Pasted => "pasted text".to_string(),
    };
    if edited && *origin != SideOrigin::Pasted {
        format!("{caption} · edited")
    } else {
        caption
    }
}

/// Whether a flow has a body of this kind that is worth comparing as JSON.
pub fn has_json_body(flow: &FlowSummary, part: ComparePart) -> bool {
    let is_json = |content_type: &Option<String>| {
        content_type
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains("json")
    };
    match part {
        ComparePart::Request => flow.request_size > 0 && is_json(&flow.request_content_type),
        ComparePart::Response => {
            flow.state == FlowState::Completed
                && flow.response_size.unwrap_or(0) > 0
                && is_json(&flow.response_content_type)
        }
    }
}

fn clock<Tz: TimeZone>(epoch_ms: u64, zone: &Tz) -> String {
    let Some(utc) = chrono::DateTime::from_timestamp_millis(epoch_ms as i64) else {
        return String::new();
    };
    let t = utc.with_timezone(zone);
    format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
}

/// `#187 GET api.shop.test/v1/cart · 12:02:40 · script`, as the side's picker lists a flow,
/// in the given time zone (the TS reads the machine's).
pub fn flow_option_in<Tz: TimeZone>(flow: &FlowSummary, zone: &Tz) -> String {
    let mut tools = Vec::new();
    for tag in &flow.tags {
        let tool = tool_of_tag(*tag);
        if !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    let mut parts = vec![
        format!("#{} {} {}{}", flow.id, flow.method, flow.host, flow.path),
        clock(flow.started_at, zone),
    ];
    parts.extend(tools.into_iter().map(|t| format!("{t:?}").to_lowercase()));
    parts.join(" · ")
}

/// [`flow_option_in`] in the machine's time zone.
pub fn flow_option(flow: &FlowSummary) -> String {
    flow_option_in(flow, &chrono::Local)
}

/// A path as shown: `flags.newCheckout` rather than `$.flags.newCheckout`; the root stays `$`.
pub fn display_path(path: &str) -> String {
    if path == "$" {
        return "$".to_string();
    }
    path.strip_prefix("$.")
        .or_else(|| path.strip_prefix('$'))
        .unwrap_or(path)
        .to_string()
}

/// One line's value in a few characters: a scalar as JSON, a container as `{…}` or `[…]`.
pub fn line_value(line: Option<&Line>) -> Option<String> {
    let line = line?;
    Some(match &line.token {
        LineToken::Scalar(value) => super::json_diff::scalar_json(value),
        LineToken::Empty(_) => line.token.bracket().unwrap_or_default().to_string(),
        LineToken::Open(c) | LineToken::Close(c) => if *c == super::json_diff::Container::Object {
            "{…}"
        } else {
            "[…]"
        }
        .to_string(),
    })
}

/// What one difference was and became; None on the side where it does not exist.
pub fn change_of(diff: &JsonDiff, difference: &Difference) -> (Option<String>, Option<String>) {
    let row = &diff.rows[difference.row];
    (
        if difference.kind == DifferenceKind::Added {
            None
        } else {
            line_value(row.left.as_ref())
        },
        if difference.kind == DifferenceKind::Removed {
            None
        } else {
            line_value(row.right.as_ref())
        },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A difference marked inside one side's text area. Offsets are bytes into the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextMark {
    pub from: usize,
    pub to: usize,
    pub kind: DifferenceKind,
}

/// Where the differences sit in one side's text, whatever its layout: a changed value is
/// marked on both sides, an added or removed one (with its member name) on its own side.
pub fn text_marks(diff: &JsonDiff, side: Side, text: &str) -> Vec<TextMark> {
    let Some(located) = locate_json(text) else {
        return Vec::new();
    };
    let mut marks = Vec::new();
    for difference in &diff.differences {
        let path = if side == Side::Left {
            &difference.left_path
        } else {
            &difference.right_path
        };
        let Some(at) = path.as_ref().and_then(|p| located.get(p)) else {
            continue;
        };
        let from = if difference.kind == DifferenceKind::Changed {
            at.from
        } else {
            at.key_from
        };
        if at.to > from {
            marks.push(TextMark {
                from,
                to: at.to,
                kind: difference.kind,
            });
        }
    }
    marks.sort_by_key(|m| m.from);
    marks
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindCounts {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
}

pub fn count_kinds(diff: &JsonDiff) -> KindCounts {
    let mut counts = KindCounts::default();
    for d in &diff.differences {
        match d.kind {
            DifferenceKind::Added => counts.added += 1,
            DifferenceKind::Removed => counts.removed += 1,
            DifferenceKind::Changed => counts.changed += 1,
        }
    }
    counts
}

/// Unchanged lines kept around each difference when the rest is folded away.
pub const CONTEXT_LINES: usize = 3;
/// A fold that would hide fewer lines than this is not worth the click.
pub const MIN_FOLD: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Row { row: usize },
    Fold { from: usize, to: usize },
}

/// What the list shows: every row, or long unchanged runs folded into one clickable line.
pub fn build_items(rows: &[DiffRow], expanded: &HashSet<usize>, show_unchanged: bool) -> Vec<Item> {
    let mut items = Vec::new();
    if show_unchanged {
        items.extend((0..rows.len()).map(|row| Item::Row { row }));
        return items;
    }
    let mut i = 0;
    while i < rows.len() {
        if rows[i].kind != RowKind::Same {
            items.push(Item::Row { row: i });
            i += 1;
            continue;
        }
        let mut j = i;
        while j < rows.len() && rows[j].kind == RowKind::Same {
            j += 1;
        }
        // Context only on the sides that face a difference.
        let from = if i == 0 { i } else { i + CONTEXT_LINES };
        let to = if j == rows.len() {
            j
        } else {
            j - CONTEXT_LINES.min(j)
        };
        // JS compares signed numbers: a run shorter than twice the context makes `to < from`.
        if to >= from && to - from >= MIN_FOLD && !expanded.contains(&from) {
            items.extend((i..from).map(|row| Item::Row { row }));
            items.push(Item::Fold { from, to });
            items.extend((to..j).map(|row| Item::Row { row }));
        } else {
            items.extend((i..j).map(|row| Item::Row { row }));
        }
        i = j;
    }
    items
}

/// The status bar's account of the comparison and the options it ran with.
pub fn status_text(diff: Option<&JsonDiff>, sort_keys: bool, problem: Option<&str>) -> String {
    let Some(diff) = diff else {
        return problem.unwrap_or("nothing to compare yet").to_string();
    };
    let n = diff.differences.len();
    [
        if n == 0 {
            "no differences".to_string()
        } else {
            format!("{n} {}", if n == 1 { "difference" } else { "differences" })
        },
        if sort_keys {
            "keys sorted, member order ignored"
        } else {
            "member order ignored"
        }
        .to_string(),
        "arrays lined up item by item".to_string(),
    ]
    .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::super::json_diff::{diff_json, DiffOptions};
    use super::*;
    use chrono::FixedOffset;
    use proxyboy_core::flow::{FlowSource, FlowTag};
    use serde_json::json;

    const OPTS: DiffOptions = DiffOptions { sort_keys: false };

    fn flow(over: impl FnOnce(&mut FlowSummary)) -> FlowSummary {
        let mut f = FlowSummary {
            id: 187,
            method: "GET".into(),
            url: "https://api.shop.test/v1/cart".into(),
            scheme: "https".into(),
            host: "api.shop.test".into(),
            path: "/v1/cart".into(),
            client: "Safari".into(),
            client_addr: "127.0.0.1:5000".into(),
            status: Some(200),
            state: FlowState::Completed,
            // 12:02:40 in the zone the tests use (UTC+0).
            started_at: 1_700_000_000_000 - 1_700_000_000_000 % 86_400_000
                + (12 * 3600 + 2 * 60 + 40) * 1000,
            duration_ms: Some(12),
            request_size: 0,
            response_size: Some(120),
            request_content_type: None,
            response_content_type: Some("application/json; charset=utf-8".into()),
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: vec![],
            is_websocket: false,
            error: None,
        };
        over(&mut f);
        f
    }

    fn utc() -> FixedOffset {
        FixedOffset::east_opt(0).unwrap()
    }

    fn before() -> Value {
        json!({ "id": "c", "items": [{ "sku": "a" }], "flags": { "newCheckout": false, "legacyCoupons": true } })
    }

    fn after() -> Value {
        json!({ "id": "c", "items": [{ "sku": "a" }, { "sku": "b", "gift": true }], "flags": { "newCheckout": true } })
    }

    #[test]
    fn origin_of_reads_a_flow_side_as_flow_actions_and_the_screen_write_it() {
        assert_eq!(
            origin_of(&flow_source(
                ComparePart::Response,
                12,
                "GET",
                "https://a.test/x"
            )),
            SideOrigin::Flow {
                id: 12,
                part: ComparePart::Response
            }
        );
        assert_eq!(
            origin_of("Request #3 · POST https://a.test/"),
            SideOrigin::Flow {
                id: 3,
                part: ComparePart::Request
            }
        );
    }

    #[test]
    fn origin_of_takes_any_other_source_for_a_file_and_none_for_pasted_text() {
        assert_eq!(
            origin_of("/Users/me/a.json"),
            SideOrigin::File {
                path: "/Users/me/a.json".into()
            }
        );
        assert_eq!(origin_of(""), SideOrigin::Pasted);
    }

    #[test]
    fn naming_the_sides_names_a_flow_by_its_id_a_file_by_its_name_and_text_by_what_it_is() {
        assert_eq!(
            side_name(
                &SideOrigin::Flow {
                    id: 187,
                    part: ComparePart::Response
                },
                "{}"
            ),
            "#187"
        );
        assert_eq!(
            side_name(
                &SideOrigin::File {
                    path: "/tmp/mocks/cart.json".into()
                },
                "{}"
            ),
            "cart.json"
        );
        assert_eq!(side_name(&SideOrigin::Pasted, "{}"), "pasted text");
        assert_eq!(side_name(&SideOrigin::Pasted, "  "), "nothing yet");
        assert_eq!(base_name("C:\\x\\y.json"), "y.json");
    }

    #[test]
    fn naming_the_sides_says_in_the_caption_which_body_it_is_and_when_it_was_edited() {
        assert_eq!(
            side_caption(
                &SideOrigin::Flow {
                    id: 9,
                    part: ComparePart::Request
                },
                false
            ),
            "#9 · request"
        );
        assert_eq!(
            side_caption(
                &SideOrigin::Flow {
                    id: 9,
                    part: ComparePart::Response
                },
                true
            ),
            "#9 · answer · edited"
        );
        assert_eq!(side_caption(&SideOrigin::Pasted, true), "pasted text");
    }

    #[test]
    fn the_flows_a_side_can_come_from_lists_a_flow_as_drawn_with_the_tools_that_touched_it() {
        assert_eq!(
            flow_option_in(&flow(|_| {}), &utc()),
            "#187 GET api.shop.test/v1/cart · 12:02:40"
        );
        assert_eq!(
            flow_option_in(&flow(|f| f.tags = vec![FlowTag::Script]), &utc()),
            "#187 GET api.shop.test/v1/cart · 12:02:40 · script"
        );
        // A tool that touched the flow twice is named once.
        assert_eq!(
            flow_option_in(
                &flow(|f| f.tags = vec![FlowTag::Script, FlowTag::Mock, FlowTag::Script]),
                &utc()
            ),
            "#187 GET api.shop.test/v1/cart · 12:02:40 · script · mock"
        );
    }

    #[test]
    fn the_flows_a_side_can_come_from_keeps_only_flows_with_a_json_body_of_the_chosen_kind() {
        assert!(has_json_body(&flow(|_| {}), ComparePart::Response));
        assert!(!has_json_body(
            &flow(|f| f.state = FlowState::Pending),
            ComparePart::Response
        ));
        assert!(!has_json_body(
            &flow(|f| f.response_content_type = Some("text/html".into())),
            ComparePart::Response
        ));
        assert!(!has_json_body(&flow(|_| {}), ComparePart::Request));
        assert!(has_json_body(
            &flow(|f| {
                f.request_size = 10;
                f.request_content_type = Some("application/json".into());
            }),
            ComparePart::Request
        ));
    }

    #[test]
    fn a_difference_counts_each_kind() {
        let diff = diff_json(&before(), &after(), OPTS);
        assert_eq!(
            count_kinds(&diff),
            KindCounts {
                added: 1,
                removed: 1,
                changed: 1
            }
        );
    }

    #[test]
    fn a_difference_says_what_it_was_and_became() {
        let diff = diff_json(&before(), &after(), OPTS);
        let find = |kind| diff.differences.iter().find(|d| d.kind == kind).unwrap();
        let changed = find(DifferenceKind::Changed);
        assert_eq!(display_path(&changed.path), "flags.newCheckout");
        assert_eq!(
            change_of(&diff, changed),
            (Some("false".to_string()), Some("true".to_string()))
        );
        assert_eq!(
            change_of(&diff, find(DifferenceKind::Added)),
            (None, Some("{…}".to_string()))
        );
        assert_eq!(
            change_of(&diff, find(DifferenceKind::Removed)),
            (Some("true".to_string()), None)
        );
    }

    #[test]
    fn a_difference_shows_the_root_and_array_paths_without_the_dollar_sign_that_leads_them() {
        assert_eq!(display_path("$"), "$");
        assert_eq!(display_path("$[2].name"), "[2].name");
    }

    fn long_diff() -> JsonDiff {
        let mut map = serde_json::Map::new();
        for i in 0..20 {
            map.insert(format!("k{i}"), json!(i));
        }
        let long = Value::Object(map.clone());
        map.insert("k19".into(), json!("x"));
        diff_json(&long, &Value::Object(map), OPTS)
    }

    #[test]
    fn build_items_folds_a_long_unchanged_run_keeping_context_next_to_the_difference() {
        let diff = long_diff();
        let items = build_items(&diff.rows, &HashSet::new(), false);
        assert_eq!(items[0], Item::Fold { from: 0, to: 17 });
        assert_eq!(
            items
                .iter()
                .filter(|i| matches!(i, Item::Row { .. }))
                .count(),
            diff.rows.len() - 17
        );
    }

    #[test]
    fn build_items_shows_every_row_when_asked_or_when_the_fold_was_opened() {
        let diff = long_diff();
        assert_eq!(
            build_items(&diff.rows, &HashSet::new(), true).len(),
            diff.rows.len()
        );
        assert_eq!(
            build_items(&diff.rows, &HashSet::from([0]), false).len(),
            diff.rows.len()
        );
    }

    #[test]
    fn status_text_counts_the_differences_and_names_the_options() {
        let diff = diff_json(&before(), &after(), OPTS);
        assert_eq!(
            status_text(Some(&diff), false, None),
            "3 differences · member order ignored · arrays lined up item by item"
        );
        assert_eq!(
            status_text(Some(&diff), true, None),
            "3 differences · keys sorted, member order ignored · arrays lined up item by item"
        );
        assert_eq!(
            status_text(None, false, Some("the left side is not valid JSON")),
            "the left side is not valid JSON"
        );
    }

    #[test]
    fn status_text_parses_a_side_into_one_of_three_states() {
        assert_eq!(parse_side(" "), Parsed::Empty);
        assert!(matches!(parse_side("{"), Parsed::Error(_)));
        assert_eq!(parse_side("[1]"), Parsed::Ok(json!([1])));
    }

    // locateJson's tests from diffParts.test.ts are in json_locate.rs.

    const LEFT: &str = r#"{"name":"Alice","age":30,"tags":["a","b"],"gone":1}"#;
    const RIGHT: &str = "{\n  \"name\": \"Alice\",\n  \"age\": 31,\n  \"tags\": [\"x\", \"a\", \"c\"],\n  \"active\": true\n}";

    fn marks_diff() -> JsonDiff {
        diff_json(
            &serde_json::from_str(LEFT).unwrap(),
            &serde_json::from_str(RIGHT).unwrap(),
            OPTS,
        )
    }

    fn texts(diff: &JsonDiff, side: Side, text: &str) -> Vec<String> {
        text_marks(diff, side, text)
            .iter()
            .map(|m| {
                format!(
                    "{}:{}",
                    format!("{:?}", m.kind).to_lowercase(),
                    &text[m.from..m.to]
                )
            })
            .collect()
    }

    #[test]
    fn text_marks_marks_changed_values_on_both_sides_and_the_rest_on_their_own_side_whatever_the_layout(
    ) {
        let diff = marks_diff();
        assert_eq!(
            texts(&diff, Side::Left, LEFT),
            vec!["changed:30", "changed:\"b\"", "removed:\"gone\":1"]
        );
        assert_eq!(
            texts(&diff, Side::Right, RIGHT),
            vec![
                "changed:31",
                "added:\"x\"",
                "changed:\"c\"",
                "added:\"active\": true"
            ]
        );
    }

    #[test]
    fn text_marks_follows_array_items_paired_across_different_indexes() {
        let diff = marks_diff();
        let changed = diff
            .differences
            .iter()
            .find(|d| d.left_path.as_deref() == Some("$.tags[1]"))
            .unwrap();
        assert_eq!(changed.right_path.as_deref(), Some("$.tags[2]"));
    }
}
