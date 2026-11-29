//! URL + method matching shared by mocks and redirects.
//!
//! Mirrored by `matchesUrl` in `src/lib/filters.ts`, which powers "Test your rule".

use regex::Regex;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchMode {
    #[default]
    Wildcard,
    Regex,
    Exact,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Matcher {
    /// The URL pattern. In wildcard mode `*` matches any run of characters and `?` one
    /// character; a pattern without a scheme applies to both http and https.
    pub url: String,
    /// "ANY" or an HTTP method.
    pub method: String,
    pub mode: MatchMode,
    /// Also match everything below the URL's path.
    pub include_subpaths: bool,
}

/// A matcher with its pattern compiled once, when the rule set is loaded.
#[derive(Clone, Debug)]
pub struct CompiledMatcher {
    method: Option<String>,
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    Regex(Regex),
    Exact {
        url: String,
        include_subpaths: bool,
    },
    /// The pattern was empty or not a valid regex.
    Never,
}

impl CompiledMatcher {
    pub fn new(matcher: &Matcher) -> Self {
        let method = match matcher.method.trim() {
            "" => None,
            m if m.eq_ignore_ascii_case("ANY") => None,
            m => Some(m.to_ascii_uppercase()),
        };
        let pattern = matcher.url.trim();
        let kind = if pattern.is_empty() {
            Kind::Never
        } else {
            match matcher.mode {
                MatchMode::Regex => Regex::new(pattern).map(Kind::Regex).unwrap_or(Kind::Never),
                MatchMode::Exact => Kind::Exact {
                    url: pattern.to_string(),
                    include_subpaths: matcher.include_subpaths,
                },
                MatchMode::Wildcard => {
                    Regex::new(&wildcard_to_regex(pattern, matcher.include_subpaths))
                        .map(Kind::Regex)
                        .unwrap_or(Kind::Never)
                }
            }
        };
        Self { method, kind }
    }

    /// False when the pattern is empty or not a valid regex: such a matcher matches nothing.
    pub fn is_usable(&self) -> bool {
        !matches!(self.kind, Kind::Never)
    }

    pub fn matches(&self, method: &str, url: &str) -> bool {
        if let Some(expected) = &self.method {
            if !expected.eq_ignore_ascii_case(method) {
                return false;
            }
        }
        match &self.kind {
            Kind::Regex(regex) => regex.is_match(url),
            Kind::Exact {
                url: pattern,
                include_subpaths,
            } => {
                url == pattern
                    || (*include_subpaths
                        && url.starts_with(pattern.as_str())
                        && (pattern.ends_with('/') || url[pattern.len()..].starts_with('/')))
            }
            Kind::Never => false,
        }
    }
}

fn wildcard_to_regex(pattern: &str, include_subpaths: bool) -> String {
    // A pattern without a scheme ("api.example.com/v1/*") applies to both http and https.
    let full = if pattern.contains("://") {
        pattern.to_string()
    } else {
        format!("*://{pattern}")
    };
    let mut out = String::with_capacity(full.len() * 2 + 12);
    out.push('^');
    for ch in full.chars() {
        match ch {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            other => out.push_str(&regex::escape(other.encode_utf8(&mut [0; 4]))),
        }
    }
    if include_subpaths {
        out.push_str("(/.*)?");
    }
    out.push('$');
    out
}

/// The literal path a rule's URL pattern starts with, e.g. `/assets/` for
/// `https://cdn.example.com/assets/*`. A mock's directory resolves files relative to it.
pub fn literal_path_prefix(pattern: &str) -> String {
    let after_scheme = pattern
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(pattern);
    let path = match after_scheme.find('/') {
        Some(index) => &after_scheme[index..],
        None => "/",
    };
    let end = path.find(['*', '?']).unwrap_or(path.len());
    path[..end].to_string()
}

/// The path a pattern stands for when it covers everything that follows that path:
/// `/v1/` for `https://api.example.com/v1/*`, and `/v1/users` for that URL with "include
/// subpaths". A redirect keeps what follows this path when it puts a new one in its
/// place. `None` when the pattern is a regex, has a wildcard elsewhere in its path, or
/// matches one path only: then there is no "rest of the path" to keep.
pub fn path_base(matcher: &Matcher) -> Option<String> {
    let pattern = matcher.url.trim();
    let after_scheme = pattern
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(pattern);
    let path = after_scheme
        .find('/')
        .map(|index| &after_scheme[index..])
        .unwrap_or("");
    match matcher.mode {
        MatchMode::Regex => None,
        // An exact URL may end in a query, which is not part of the path.
        MatchMode::Exact => {
            (matcher.include_subpaths && !path.contains('?')).then(|| path.to_string())
        }
        MatchMode::Wildcard => {
            let (base, open) = match path.strip_suffix('*') {
                Some(base) => (base, true),
                None => (path, false),
            };
            ((open || matcher.include_subpaths) && !base.contains(['*', '?']))
                .then(|| base.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(
        url: &str,
        method: &str,
        mode: MatchMode,
        include_subpaths: bool,
    ) -> CompiledMatcher {
        CompiledMatcher::new(&Matcher {
            url: url.into(),
            method: method.into(),
            mode,
            include_subpaths,
        })
    }

    #[test]
    fn wildcard_star_spans_query_strings() {
        let m = matcher(
            "https://api.example.com/v1/application/info*",
            "GET",
            MatchMode::Wildcard,
            false,
        );
        assert!(m.matches(
            "GET",
            "https://api.example.com/v1/application/info?build=3204&platform=android"
        ));
        assert!(m.matches("GET", "https://api.example.com/v1/application/info"));
        assert!(!m.matches("GET", "https://api.example.com/v1/application"));
        assert!(!m.matches("POST", "https://api.example.com/v1/application/info"));
    }

    #[test]
    fn wildcard_without_trailing_star_is_anchored() {
        let m = matcher(
            "https://api.example.com/v1/users",
            "ANY",
            MatchMode::Wildcard,
            false,
        );
        assert!(m.matches("DELETE", "https://api.example.com/v1/users"));
        assert!(!m.matches("GET", "https://api.example.com/v1/users/7"));
        assert!(!m.matches("GET", "https://api.example.com/v1/users?page=2"));
    }

    #[test]
    fn wildcard_escapes_regex_characters() {
        let m = matcher(
            "https://api.example.com/a+b(c)",
            "ANY",
            MatchMode::Wildcard,
            false,
        );
        assert!(m.matches("GET", "https://api.example.com/a+b(c)"));
        assert!(!m.matches("GET", "https://apiXexample.com/a+b(c)"));
    }

    #[test]
    fn pattern_without_scheme_matches_both_schemes() {
        let m = matcher("api.example.com/v1/*", "ANY", MatchMode::Wildcard, false);
        assert!(m.matches("GET", "https://api.example.com/v1/a"));
        assert!(m.matches("GET", "http://api.example.com/v1/a"));
        assert!(!m.matches("GET", "https://other.example.com/v1/a"));
    }

    #[test]
    fn include_subpaths_extends_wildcard_and_exact() {
        let wild = matcher(
            "https://api.example.com/v1/users",
            "ANY",
            MatchMode::Wildcard,
            true,
        );
        assert!(wild.matches("GET", "https://api.example.com/v1/users/7/orders"));
        assert!(!wild.matches("GET", "https://api.example.com/v1/users-archive"));

        let exact = matcher(
            "https://api.example.com/v1/users",
            "ANY",
            MatchMode::Exact,
            true,
        );
        assert!(exact.matches("GET", "https://api.example.com/v1/users"));
        assert!(exact.matches("GET", "https://api.example.com/v1/users/7"));
        assert!(!exact.matches("GET", "https://api.example.com/v1/users-archive"));
    }

    #[test]
    fn scheme_wildcard_matches_http_and_https_only_on_the_given_host_and_path() {
        let m = matcher(
            "*://api.example.com/v1/*",
            "ANY",
            MatchMode::Wildcard,
            false,
        );
        assert!(m.matches("GET", "https://api.example.com/v1/users"));
        assert!(m.matches("GET", "http://api.example.com/v1/users"));
        assert!(!m.matches("GET", "https://other.example.com/v1/users"));
        assert!(!m.matches("GET", "https://api.example.com/v2/x"));
    }

    #[test]
    fn scheme_wildcard_and_missing_scheme_give_the_same_answers() {
        let with = matcher(
            "*://api.example.com/v1/*",
            "ANY",
            MatchMode::Wildcard,
            false,
        );
        let without = matcher("api.example.com/v1/*", "ANY", MatchMode::Wildcard, false);
        for url in [
            "https://api.example.com/v1/users",
            "http://api.example.com/v1/users",
            "https://other.example.com/v1/users",
            "https://api.example.com/v2/x",
        ] {
            assert_eq!(
                with.matches("GET", url),
                without.matches("GET", url),
                "{url}"
            );
        }
    }

    #[test]
    fn scheme_wildcard_with_subpaths_stops_at_a_longer_sibling_name() {
        let m = matcher("*://api.example.com/v1", "ANY", MatchMode::Wildcard, true);
        assert!(m.matches("GET", "https://api.example.com/v1"));
        assert!(m.matches("GET", "http://api.example.com/v1/users"));
        assert!(!m.matches("GET", "https://api.example.com/v10"));
    }

    #[test]
    fn regex_mode_searches_the_url() {
        let m = matcher(r"/v\d+/users/\d+$", "ANY", MatchMode::Regex, false);
        assert!(m.matches("GET", "https://api.example.com/v2/users/42"));
        assert!(!m.matches("GET", "https://api.example.com/v2/users/me"));
    }

    #[test]
    fn invalid_or_empty_patterns_never_match() {
        assert!(!matcher("([", "ANY", MatchMode::Regex, false)
            .matches("GET", "https://a.example.com/(["));
        assert!(!matcher("  ", "ANY", MatchMode::Wildcard, false)
            .matches("GET", "https://a.example.com/"));
    }

    #[test]
    fn path_base_is_the_path_before_a_closing_star_or_below_subpaths() {
        let base = |url: &str, mode, include_subpaths| {
            path_base(&Matcher {
                url: url.into(),
                method: "ANY".into(),
                mode,
                include_subpaths,
            })
        };
        assert_eq!(
            base("https://api.example.com/v1/*", MatchMode::Wildcard, false).as_deref(),
            Some("/v1/")
        );
        assert_eq!(
            base("api.example.com/v1/users*", MatchMode::Wildcard, false).as_deref(),
            Some("/v1/users")
        );
        assert_eq!(
            base(
                "https://api.example.com/v1/users",
                MatchMode::Wildcard,
                true
            )
            .as_deref(),
            Some("/v1/users")
        );
        assert_eq!(
            base("https://api.example.com", MatchMode::Wildcard, true).as_deref(),
            Some("")
        );
        assert_eq!(
            base("https://api.example.com/v1/users", MatchMode::Exact, true).as_deref(),
            Some("/v1/users")
        );
        // One path only, a wildcard in the middle, a star on the host, a regex: nothing to keep.
        assert_eq!(
            base(
                "https://api.example.com/v1/users",
                MatchMode::Wildcard,
                false
            ),
            None
        );
        assert_eq!(
            base(
                "https://api.example.com/*/users/*",
                MatchMode::Wildcard,
                false
            ),
            None
        );
        assert_eq!(
            base("https://api.example.com*", MatchMode::Wildcard, false),
            None
        );
        assert_eq!(
            base("https://api.example.com/v1/users", MatchMode::Exact, false),
            None
        );
        assert_eq!(
            base(
                "https://api.example.com/v1/users?page=2",
                MatchMode::Exact,
                true
            ),
            None
        );
        assert_eq!(base("/v1/.*", MatchMode::Regex, false), None);
    }

    #[test]
    fn literal_prefix_stops_at_the_first_wildcard() {
        assert_eq!(
            literal_path_prefix("https://cdn.example.com/assets/*"),
            "/assets/"
        );
        assert_eq!(
            literal_path_prefix("cdn.example.com/static/js/app?.js"),
            "/static/js/app"
        );
        assert_eq!(literal_path_prefix("https://cdn.example.com"), "/");
    }
}
