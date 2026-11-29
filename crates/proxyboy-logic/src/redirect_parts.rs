//! The parts of an address a redirect changes, and what is wrong with a draft.
//! Port of `src/features/redirect/redirectParts.ts`.

use super::drafts::split_host_url;
use proxyboy_core::rules::matcher::{MatchMode, Matcher};
use proxyboy_core::rules::RedirectRule;

/// The five parts of an address a redirect can change, in the order the screen lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Scheme,
    Host,
    Port,
    Path,
    Query,
}

pub const PARTS: [Part; 5] = [
    Part::Scheme,
    Part::Host,
    Part::Port,
    Part::Path,
    Part::Query,
];

/// What a part of the matched requests looks like, as text; None when the match does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrivesAs {
    pub scheme: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub path: Option<String>,
    pub query: Option<String>,
}

impl ArrivesAs {
    pub fn get(&self, part: Part) -> Option<&str> {
        match part {
            Part::Scheme => self.scheme.as_deref(),
            Part::Host => self.host.as_deref(),
            Part::Port => self.port.as_deref(),
            Part::Path => self.path.as_deref(),
            Part::Query => self.query.as_deref(),
        }
    }
}

fn default_port(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" => Some("80"),
        "https" => Some("443"),
        _ => None,
    }
}

/// Splits `host[:port]`: `^(\[[^\]]*\])(?::(\d+))?$`, else `^(.*?)(?::(\d+))?$`.
fn split_authority(authority: &str) -> (String, Option<String>) {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if authority.starts_with('[') {
        if let Some(close) = authority.find(']') {
            let (host, after) = authority.split_at(close + 1);
            if after.is_empty() {
                return (host.to_string(), None);
            }
            if let Some(port) = after.strip_prefix(':').filter(|p| digits(p)) {
                return (host.to_string(), Some(port.to_string()));
            }
        }
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if digits(port) {
            return (host.to_string(), Some(port.to_string()));
        }
    }
    (authority.to_string(), None)
}

/// Index of the first of `/`, `?` or `#`.
fn first_delimiter(text: &str) -> Option<usize> {
    text.find(['/', '?', '#'])
}

/// Reads the parts of the requests a rule takes from its match, for the "arrives as"
/// column: `https://search.shop.test/v2/*` arrives as https, search.shop.test, 443, /v2/*
/// and any query. None when the match is not an address (a regex, or no host).
pub fn arrives_as(matcher: &Matcher) -> Option<ArrivesAs> {
    let pattern = matcher.url.trim();
    if pattern.is_empty() || matcher.mode == MatchMode::Regex {
        return None;
    }

    // A pattern without a scheme applies to http and https alike, as the engine reads it.
    let (raw_scheme, rest) = match pattern.find("://") {
        Some(at) => (pattern[..at].to_lowercase(), &pattern[at + 3..]),
        None => ("*".to_string(), pattern),
    };

    let end = first_delimiter(rest);
    let authority = end.map_or(rest, |e| &rest[..e]);
    let tail = end.map_or("", |e| &rest[e..]);
    if authority.is_empty() {
        return None;
    }

    // An IPv6 address in brackets has colons of its own; a port follows the closing bracket.
    let (host, explicit_port) = split_authority(authority);

    let any_scheme = raw_scheme == "*" || raw_scheme.is_empty();
    let scheme = if any_scheme {
        "http or https".to_string()
    } else {
        raw_scheme.clone()
    };
    let port = explicit_port.or_else(|| {
        if any_scheme {
            None
        } else {
            default_port(&raw_scheme).map(str::to_string)
        }
    });

    let q = tail.find('?');
    let path_part = q.map_or(tail, |q| &tail[..q]);
    let query_part = q.map(|q| &tail[q + 1..]);
    let path = if path_part.is_empty() { "/" } else { path_part };
    // With no query in the pattern, a wildcard in the path (it runs over the "?" too), or everything below it, takes any query.
    let any_query = matcher.include_subpaths
        || (matcher.mode == MatchMode::Wildcard && path_part.contains('*'));
    let query = match query_part {
        Some(q) => {
            if q.is_empty() {
                "none"
            } else {
                q
            }
        }
        None => {
            if any_query {
                "*"
            } else {
                "none"
            }
        }
    };

    Some(ArrivesAs {
        scheme: Some(scheme),
        host: Some(host),
        port,
        path: Some(path.to_string()),
        query: Some(query.to_string()),
    })
}

/// The draft as it would be saved: a URL in the host field split over the empty fields, and the fields trimmed.
pub fn normalize_redirect(rule: &RedirectRule) -> RedirectRule {
    let split = split_host_url(rule);
    RedirectRule {
        to_scheme: split.to_scheme.trim().to_lowercase(),
        to_host: split.to_host.trim().to_string(),
        to_path: split.to_path.trim().to_string(),
        to_query: split
            .to_query
            .trim()
            .strip_prefix('?')
            .unwrap_or(split.to_query.trim())
            .to_string(),
        ..split
    }
}

/// Why a redirect cannot be saved, in a sentence; None when it can.
pub fn redirect_problem(draft: &RedirectRule) -> Option<&'static str> {
    let rule = normalize_redirect(draft);
    if rule.matcher.url.trim().is_empty() {
        return Some("Enter the URL this redirect should match");
    }
    if rule.to_scheme.is_empty()
        && rule.to_host.is_empty()
        && rule.to_port.is_none()
        && rule.to_path.is_empty()
        && rule.to_query.is_empty()
    {
        return Some("Fill at least one \"leaves as\" field");
    }
    if !rule.to_scheme.is_empty() && rule.to_scheme != "http" && rule.to_scheme != "https" {
        return Some("The scheme can be http or https, or empty to keep it");
    }
    // The port is a u16, so only 0 is out of range here (the TS also checks > 65535).
    if rule.to_port == Some(0) {
        return Some("The port is a number from 1 to 65535, or empty");
    }
    None
}

/// One piece of an address, and whether it differs from the same piece of the other address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub changed: bool,
}

struct Pieces<'a> {
    scheme: &'a str,
    authority: &'a str,
    path: &'a str,
    query: &'a str,
}

fn pieces(url: &str) -> Pieces<'_> {
    let (scheme, rest) = match url.find("://") {
        Some(at) => (&url[..at], &url[at + 3..]),
        None => ("", url),
    };
    let end = first_delimiter(rest);
    let authority = end.map_or(rest, |e| &rest[..e]);
    let tail = end.map_or("", |e| &rest[e..]);
    match tail.find(['?', '#']) {
        Some(q) => Pieces {
            scheme,
            authority,
            path: &tail[..q],
            query: &tail[q..],
        },
        None => Pieces {
            scheme,
            authority,
            path: tail,
            query: "",
        },
    }
}

/// `sent` cut into scheme, host and port, path and query, each marked where it differs
/// from the same part of `asked`. The text is `sent` exactly as given.
pub fn diff_url(asked: &str, sent: &str) -> Vec<Segment> {
    let a = pieces(asked);
    let b = pieces(sent);
    let mut segments = Vec::new();
    let seg = |text: &str, changed: bool| Segment {
        text: text.to_string(),
        changed,
    };
    if !b.scheme.is_empty() {
        segments.push(seg(
            b.scheme,
            b.scheme.to_lowercase() != a.scheme.to_lowercase(),
        ));
        segments.push(seg("://", false));
    }
    segments.push(seg(
        b.authority,
        b.authority.to_lowercase() != a.authority.to_lowercase(),
    ));
    if !b.path.is_empty() {
        segments.push(seg(b.path, b.path != a.path));
    }
    if !b.query.is_empty() {
        segments.push(seg(b.query, b.query != a.query));
    }
    segments.retain(|s| !s.text.is_empty());
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(url: &str) -> Matcher {
        Matcher {
            url: url.to_string(),
            method: "ANY".to_string(),
            mode: MatchMode::Wildcard,
            include_subpaths: false,
        }
    }

    fn rule(over: impl FnOnce(&mut RedirectRule)) -> RedirectRule {
        let mut r = RedirectRule {
            id: "r".into(),
            name: "Untitled".into(),
            enabled: true,
            matcher: matcher("https://a.test/*"),
            ..RedirectRule::default()
        };
        over(&mut r);
        r
    }

    fn arrives(scheme: &str, host: &str, port: Option<&str>, path: &str, query: &str) -> ArrivesAs {
        ArrivesAs {
            scheme: Some(scheme.into()),
            host: Some(host.into()),
            port: port.map(Into::into),
            path: Some(path.into()),
            query: Some(query.into()),
        }
    }

    #[test]
    fn arrives_as_reads_a_wildcard_address_with_the_port_of_its_scheme_and_any_query() {
        assert_eq!(
            arrives_as(&matcher("https://search.shop.test/v2/*")),
            Some(arrives(
                "https",
                "search.shop.test",
                Some("443"),
                "/v2/*",
                "*"
            ))
        );
    }

    #[test]
    fn arrives_as_gives_no_single_scheme_or_port_to_a_pattern_for_both() {
        assert_eq!(
            arrives_as(&matcher("*://api.test/v1/*")),
            Some(arrives("http or https", "api.test", None, "/v1/*", "*"))
        );
        assert_eq!(
            arrives_as(&matcher("api.test/v1/*")),
            Some(arrives("http or https", "api.test", None, "/v1/*", "*"))
        );
    }

    #[test]
    fn arrives_as_takes_a_port_and_a_query_written_in_the_pattern() {
        let exact = Matcher {
            mode: MatchMode::Exact,
            ..matcher("http://localhost:8080/x?debug=1")
        };
        assert_eq!(
            arrives_as(&exact),
            Some(arrives("http", "localhost", Some("8080"), "/x", "debug=1"))
        );
        let v6 = arrives_as(&matcher("http://[::1]:8080/x")).unwrap();
        assert_eq!(
            (v6.host.as_deref(), v6.port.as_deref(), v6.query.as_deref()),
            (Some("[::1]"), Some("8080"), Some("none"))
        );
    }

    #[test]
    fn arrives_as_has_no_query_without_a_wildcard_unless_everything_below_the_path_counts() {
        assert_eq!(
            arrives_as(&matcher("*/collect")).unwrap().query.as_deref(),
            Some("none")
        );
        let below = Matcher {
            include_subpaths: true,
            ..matcher("https://a.test/v1")
        };
        assert_eq!(arrives_as(&below).unwrap().query.as_deref(), Some("*"));
        assert_eq!(
            arrives_as(&matcher("https://a.test"))
                .unwrap()
                .path
                .as_deref(),
            Some("/")
        );
    }

    #[test]
    fn arrives_as_says_nothing_for_a_regex_or_a_pattern_without_a_host() {
        assert_eq!(
            arrives_as(&Matcher {
                mode: MatchMode::Regex,
                ..matcher("^https://a")
            }),
            None
        );
        assert_eq!(arrives_as(&matcher("/only/a/path")), None);
        assert_eq!(arrives_as(&matcher(" ")), None);
    }

    #[test]
    fn normalize_redirect_splits_a_url_in_the_host_field_and_trims_the_rest() {
        let n = normalize_redirect(&rule(|r| {
            r.to_host = " https://stage.test:8443/api?x=1 ".into();
            r.to_scheme = " HTTP ".into();
        }));
        assert_eq!(
            (
                n.to_scheme.as_str(),
                n.to_host.as_str(),
                n.to_port,
                n.to_path.as_str(),
                n.to_query.as_str()
            ),
            ("http", "stage.test", Some(8443), "/api", "x=1")
        );
        assert_eq!(
            normalize_redirect(&rule(|r| r.to_query = "?a=1 ".into())).to_query,
            "a=1"
        );
    }

    #[test]
    fn redirect_problem_wants_a_match_one_field_a_known_scheme_and_a_real_port() {
        let has = |problem: Option<&str>, needle: &str| problem.is_some_and(|p| p.contains(needle));
        assert!(has(
            redirect_problem(&rule(|r| {
                r.matcher = matcher("");
                r.to_host = "x".into();
            })),
            "URL"
        ));
        assert!(has(redirect_problem(&rule(|_| {})), "at least one"));
        assert!(has(
            redirect_problem(&rule(|r| r.to_scheme = "ftp".into())),
            "http or https"
        ));
        assert!(has(
            redirect_problem(&rule(|r| r.to_port = Some(0))),
            "1 to 65535"
        ));
        assert_eq!(
            redirect_problem(&rule(|r| r.to_host = "https://stage.test".into())),
            None
        );
        assert_eq!(redirect_problem(&rule(|r| r.to_port = Some(3000))), None);
    }

    fn seg(text: &str, changed: bool) -> Segment {
        Segment {
            text: text.into(),
            changed,
        }
    }

    #[test]
    fn diff_url_marks_the_parts_of_the_new_address_that_differ() {
        assert_eq!(
            diff_url(
                "https://search.shop.test/v2/suggest?q=lapt",
                "http://localhost:3000/v2/suggest?q=lapt"
            ),
            vec![
                seg("http", true),
                seg("://", false),
                seg("localhost:3000", true),
                seg("/v2/suggest", false),
                seg("?q=lapt", false)
            ]
        );
    }

    #[test]
    fn diff_url_marks_a_new_path_or_query_and_a_query_that_went_away_is_no_segment() {
        let changed: Vec<bool> = diff_url("https://a.test/v1/x?q=1", "https://a.test/v2/x?debug=1")
            .iter()
            .map(|s| s.changed)
            .collect();
        assert_eq!(changed, vec![false, false, false, true, true]);
        let texts: Vec<String> = diff_url("https://a.test/x?q=1", "https://a.test/x")
            .into_iter()
            .map(|s| s.text)
            .collect();
        assert_eq!(texts, vec!["https", "://", "a.test", "/x"]);
    }
}
