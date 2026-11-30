//! The order of the pinned hosts in the sources column. Ported from `src/lib/pins.ts`.
//! pins.ts has no test file; the cases below pin what its comments promise.

use std::collections::HashMap;

/// Order of the pinned hosts in the sources column: by name, busiest first, last pinned
/// first, or as arranged by dragging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedSort {
    Name,
    Requests,
    Recent,
    Manual,
}

pub const PINNED_SORTS: [PinnedSort; 4] = [
    PinnedSort::Name,
    PinnedSort::Requests,
    PinnedSort::Recent,
    PinnedSort::Manual,
];

impl PinnedSort {
    /// The word saved under `pinnedSort` in the prefs.
    pub fn id(self) -> &'static str {
        match self {
            PinnedSort::Name => "name",
            PinnedSort::Requests => "requests",
            PinnedSort::Recent => "recent",
            PinnedSort::Manual => "manual",
        }
    }

    pub fn from_id(id: &str) -> Option<PinnedSort> {
        PINNED_SORTS.into_iter().find(|s| s.id() == id)
    }
}

/// ASCII punctuation and symbols in the order of ICU's root collation (CLDR), which
/// puts them all before digits and letters.
const ROOT_PUNCTUATION: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

/// The primary weight of a character under ICU's root collation, for the characters
/// host and app names hold: whitespace, then punctuation in `ROOT_PUNCTUATION` order,
/// then digits, then letters case-insensitively; anything else after, by code point.
fn primary_weight(ch: char) -> (u8, u32) {
    if ch.is_whitespace() {
        return (0, ch as u32);
    }
    if let Some(at) = ROOT_PUNCTUATION.find(ch) {
        return (1, at as u32);
    }
    if ch.is_ascii_digit() {
        return (2, ch as u32);
    }
    let lower = ch.to_lowercase().next().unwrap_or(ch);
    if lower.is_ascii_lowercase() {
        return (3, lower as u32);
    }
    (4, lower as u32)
}

/// `a.localeCompare(b)` for host and app names: ICU's root collation, which compares
/// the characters' primary weights first (punctuation, then digits, then letters, case
/// ignored) and puts lower case before upper on a tie. ICU's collation also folds
/// accents; hosts are ASCII.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.chars()
        .map(primary_weight)
        .cmp(b.chars().map(primary_weight))
        .then_with(|| b.cmp(a))
}

/// Every pinned host in the chosen order, including hosts with no traffic at the moment.
/// `pinned_hosts` is in the order the hosts were pinned; `manual` is the order left by the
/// last drag, and a host pinned since then goes after it.
pub fn order_pinned(
    pinned_hosts: &[String],
    counts: &HashMap<String, usize>,
    sort: PinnedSort,
    manual: &[String],
) -> Vec<String> {
    let mut hosts: Vec<String> = pinned_hosts.to_vec();
    match sort {
        PinnedSort::Name => hosts.sort_by(|a, b| locale_compare(a, b)),
        PinnedSort::Requests => hosts.sort_by(|a, b| {
            let (ca, cb) = (
                counts.get(a).copied().unwrap_or(0),
                counts.get(b).copied().unwrap_or(0),
            );
            cb.cmp(&ca).then_with(|| locale_compare(a, b))
        }),
        PinnedSort::Recent => hosts.reverse(),
        PinnedSort::Manual => {
            let position: HashMap<&String, usize> =
                manual.iter().enumerate().map(|(i, h)| (h, i)).collect();
            // The sort is stable, so hosts without a position keep their pin order.
            hosts.sort_by_key(|h| position.get(h).copied().unwrap_or(manual.len()));
        }
    }
    hosts
}

/// Moves `host` so that it sits before the item now at `index` of `shown` (at the end
/// when `index` is `shown.len()`). `shown` is the part of `all` that is on screen, in the
/// same order; the other items of `all` keep their places. None when the move changes
/// nothing.
pub fn move_pinned(
    all: &[String],
    shown: &[String],
    host: &str,
    index: usize,
) -> Option<Vec<String>> {
    let from = shown.iter().position(|h| h == host)?;
    if index == from || index == from + 1 {
        return None;
    }
    let mut moved: Vec<&String> = shown.iter().filter(|other| *other != host).collect();
    let at = if index > from { index - 1 } else { index };
    let host_ref = &shown[from];
    moved.insert(at.min(moved.len()), host_ref);
    let on_screen: std::collections::HashSet<&String> = shown.iter().collect();
    let mut next = 0;
    Some(
        all.iter()
            .map(|other| {
                if on_screen.contains(other) {
                    next += 1;
                    moved[next - 1].clone()
                } else {
                    other.clone()
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn counts(items: &[(&str, usize)]) -> HashMap<String, usize> {
        items.iter().map(|(h, n)| (h.to_string(), *n)).collect()
    }

    #[test]
    fn names_compare_as_locale_compare_does() {
        let mut hosts = vec!["api.test.com", "api.test:8443"];
        hosts.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(hosts, ["api.test:8443", "api.test.com"]);
        let mut hosts = vec!["a1.test", "a-b.test", "a_b.test"];
        hosts.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(hosts, ["a_b.test", "a-b.test", "a1.test"]);
        let mut hosts = vec!["B.test", "a.test", "b.test"];
        hosts.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(hosts, ["a.test", "b.test", "B.test"]);
    }

    #[test]
    fn orders_by_name() {
        let pinned = v(&["b.test", "A.test", "c.test"]);
        assert_eq!(
            order_pinned(&pinned, &HashMap::new(), PinnedSort::Name, &[]),
            v(&["A.test", "b.test", "c.test"])
        );
    }

    #[test]
    fn orders_busiest_first_then_by_name() {
        let pinned = v(&["a.test", "b.test", "c.test"]);
        let c = counts(&[("c.test", 5), ("a.test", 1), ("b.test", 1)]);
        assert_eq!(
            order_pinned(&pinned, &c, PinnedSort::Requests, &[]),
            v(&["c.test", "a.test", "b.test"])
        );
    }

    #[test]
    fn orders_last_pinned_first() {
        let pinned = v(&["a.test", "b.test", "c.test"]);
        assert_eq!(
            order_pinned(&pinned, &HashMap::new(), PinnedSort::Recent, &[]),
            v(&["c.test", "b.test", "a.test"])
        );
    }

    #[test]
    fn manual_follows_the_last_drag_and_a_new_pin_goes_after_it() {
        let pinned = v(&["a.test", "b.test", "c.test", "d.test"]);
        let manual = v(&["c.test", "a.test"]);
        assert_eq!(
            order_pinned(&pinned, &HashMap::new(), PinnedSort::Manual, &manual),
            v(&["c.test", "a.test", "b.test", "d.test"])
        );
    }

    #[test]
    fn move_pinned_puts_the_host_before_the_item_at_the_index() {
        let all = v(&["a", "b", "c", "d"]);
        assert_eq!(
            move_pinned(&all, &all, "d", 1),
            Some(v(&["a", "d", "b", "c"]))
        );
        assert_eq!(
            move_pinned(&all, &all, "a", 4),
            Some(v(&["b", "c", "d", "a"]))
        );
        assert_eq!(
            move_pinned(&all, &all, "a", 3),
            Some(v(&["b", "c", "a", "d"]))
        );
    }

    #[test]
    fn move_pinned_changes_nothing_in_place_or_for_an_unknown_host() {
        let all = v(&["a", "b", "c"]);
        assert_eq!(move_pinned(&all, &all, "b", 1), None);
        assert_eq!(move_pinned(&all, &all, "b", 2), None);
        assert_eq!(move_pinned(&all, &all, "x", 0), None);
    }

    #[test]
    fn move_pinned_leaves_hosts_that_are_not_shown_in_place() {
        let all = v(&["a", "x", "b", "y", "c"]);
        let shown = v(&["a", "b", "c"]);
        assert_eq!(
            move_pinned(&all, &shown, "c", 0),
            Some(v(&["c", "x", "a", "y", "b"]))
        );
    }
}
