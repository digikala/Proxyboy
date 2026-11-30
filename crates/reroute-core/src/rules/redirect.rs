//! Redirect: send a request to a different scheme, host, port, path or query.

use super::{matcher, RedirectRule};
use hyper::http::Uri;

/// Where a request is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub scheme: String,
    pub host: String,
    /// `None` means the scheme's default port.
    pub port: Option<u16>,
    pub path: String,
    pub query: Option<String>,
}

impl Target {
    pub fn default_port(&self) -> u16 {
        if self.scheme == "https" {
            443
        } else {
            80
        }
    }

    /// `host` or `host:port`, leaving out the scheme's default port.
    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        match self.port {
            Some(port) if port != self.default_port() => format!("{host}:{port}"),
            _ => host,
        }
    }

    /// Reads an absolute http, https, ws or wss URL the way the pipeline reads the URI of a
    /// request it receives: ws and wss become http and https, an explicit port is kept as
    /// written, and a URL without a path has the path `/`.
    pub fn from_url(url: &str) -> Result<Target, String> {
        let bad = || format!("Not an absolute http(s) or ws(s) URL: {url}");
        let uri: Uri = url.trim().parse().map_err(|_| bad())?;
        let scheme = match uri.scheme_str() {
            Some("https") | Some("wss") => "https",
            Some("http") | Some("ws") => "http",
            _ => return Err(bad()),
        };
        let host = uri.host().ok_or_else(bad)?;
        Ok(Target {
            scheme: scheme.to_string(),
            host: host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string(),
            port: uri.port_u16(),
            path: uri.path().to_string(),
            query: uri.query().map(str::to_string),
        })
    }

    pub fn path_and_query(&self) -> String {
        match &self.query {
            Some(query) if !query.is_empty() => format!("{}?{}", self.path, query),
            _ => self.path.clone(),
        }
    }

    pub fn url(&self) -> String {
        format!(
            "{}://{}{}",
            self.scheme,
            self.authority(),
            self.path_and_query()
        )
    }
}

/// Applies the rule's non-empty fields to `original`.
pub fn apply(rule: &RedirectRule, original: &Target) -> Target {
    let scheme = match rule.to_scheme.trim().to_ascii_lowercase().as_str() {
        "" => original.scheme.clone(),
        s => s.to_string(),
    };
    let host = match rule.to_host.trim() {
        "" => original.host.clone(),
        h => h.to_string(),
    };
    let port = match rule.to_port {
        Some(port) => Some(port),
        // A new host or scheme implies that side's default port, not the old explicit one.
        None if host != original.host || scheme != original.scheme => None,
        None => original.port,
    };
    let path = match rule.to_path.trim() {
        "" => original.path.clone(),
        p => {
            let new = if p.starts_with('/') {
                p.to_string()
            } else {
                format!("/{p}")
            };
            // A rule for everything below a path moves that path and keeps what follows it:
            // `/v1/*` to `/v2/` sends `/v1/users/7` to `/v2/users/7`.
            match matcher::path_base(&rule.matcher) {
                Some(base) => match original.path.strip_prefix(base.as_str()) {
                    Some(rest) => join_rest(&new, &base, rest),
                    None => new,
                },
                None => new,
            }
        }
    };
    let query = match rule.to_query.trim().trim_start_matches('?') {
        "" => original.query.clone(),
        q => Some(q.to_string()),
    };
    Target {
        scheme,
        host,
        port,
        path,
        query,
    }
}

/// The URL a request for `url` would be sent to under `rule`, for trying a rule that may not
/// be saved yet. It runs the same `apply` as the pipeline but does not check that the rule's
/// matcher matches `url`: it shows what the rule's fields do to whatever URL it is given.
pub fn preview(rule: &RedirectRule, url: &str) -> Result<String, String> {
    Ok(apply(rule, &Target::from_url(url)?).url())
}

/// Puts `rest`, the part of the request's path that followed `base`, after the new path.
fn join_rest(new: &str, base: &str, rest: &str) -> String {
    if rest.is_empty() {
        new.to_string()
    } else if base.ends_with('/') || rest.starts_with('/') {
        // `rest` is one or more whole segments: exactly one slash goes between.
        format!(
            "{}/{}",
            new.trim_end_matches('/'),
            rest.trim_start_matches('/')
        )
    } else {
        // `rest` finishes a name the pattern cut short: `/users*` matching `/users-archive`.
        format!("{new}{rest}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::matcher::{MatchMode, Matcher};

    fn original() -> Target {
        Target {
            scheme: "https".into(),
            host: "api.example.com".into(),
            port: None,
            path: "/v1/users".into(),
            query: Some("page=2".into()),
        }
    }

    #[test]
    fn host_only_keeps_everything_else() {
        let rule = RedirectRule {
            to_host: "stage.example.com".into(),
            ..Default::default()
        };
        assert_eq!(
            apply(&rule, &original()).url(),
            "https://stage.example.com/v1/users?page=2"
        );
    }

    #[test]
    fn scheme_change_drops_to_the_new_default_port() {
        let rule = RedirectRule {
            to_scheme: "http".into(),
            to_host: "localhost".into(),
            to_port: Some(3000),
            ..Default::default()
        };
        assert_eq!(
            apply(&rule, &original()).url(),
            "http://localhost:3000/v1/users?page=2"
        );

        let rule = RedirectRule {
            to_scheme: "http".into(),
            ..Default::default()
        };
        let from = Target {
            port: Some(8443),
            ..original()
        };
        assert_eq!(
            apply(&rule, &from).url(),
            "http://api.example.com/v1/users?page=2"
        );
    }

    #[test]
    fn path_only_keeps_an_explicit_port() {
        let rule = RedirectRule {
            to_path: "v2/people".into(),
            ..Default::default()
        };
        let from = Target {
            port: Some(8443),
            ..original()
        };
        assert_eq!(
            apply(&rule, &from).url(),
            "https://api.example.com:8443/v2/people?page=2"
        );
    }

    fn moved(url: &str, include_subpaths: bool, to_path: &str, path: &str) -> String {
        let matcher = Matcher {
            url: url.into(),
            method: "ANY".into(),
            mode: MatchMode::Wildcard,
            include_subpaths,
        };
        let rule = RedirectRule {
            matcher,
            to_host: "stage.example.com".into(),
            to_path: to_path.into(),
            ..Default::default()
        };
        apply(
            &rule,
            &Target {
                path: path.into(),
                ..original()
            },
        )
        .url()
    }

    #[test]
    fn a_rule_for_everything_below_a_path_keeps_what_follows_it() {
        let url = "https://api.example.com/discovery/api/*";
        assert_eq!(
            moved(url, false, "/api/", "/discovery/api/v1/category/11612"),
            "https://stage.example.com/api/v1/category/11612?page=2"
        );
        // With or without the closing slash on the new path.
        assert_eq!(
            moved(url, false, "/api", "/discovery/api/v1/home"),
            "https://stage.example.com/api/v1/home?page=2"
        );
        assert_eq!(
            moved(url, false, "/", "/discovery/api/v1/home"),
            "https://stage.example.com/v1/home?page=2"
        );
        assert_eq!(
            moved(url, false, "/api/", "/discovery/api/"),
            "https://stage.example.com/api/?page=2"
        );
    }

    #[test]
    fn subpaths_and_cut_short_names_are_kept_too() {
        let url = "https://api.example.com/v1/users";
        assert_eq!(
            moved(url, true, "/v2/people", "/v1/users/7/orders"),
            "https://stage.example.com/v2/people/7/orders?page=2"
        );
        assert_eq!(
            moved(url, true, "/v2/people/", "/v1/users/7"),
            "https://stage.example.com/v2/people/7?page=2"
        );
        assert_eq!(
            moved(url, true, "/v2/people", "/v1/users"),
            "https://stage.example.com/v2/people?page=2"
        );
        assert_eq!(
            moved(
                "https://api.example.com/v1/users*",
                false,
                "/v2/people",
                "/v1/users-archive"
            ),
            "https://stage.example.com/v2/people-archive?page=2"
        );
    }

    #[test]
    fn a_rule_for_one_path_replaces_it_whole() {
        assert_eq!(
            moved(
                "https://api.example.com/v1/users",
                false,
                "/v2/people",
                "/v1/users"
            ),
            "https://stage.example.com/v2/people?page=2"
        );
        // A wildcard in the middle leaves no single "rest" to keep.
        assert_eq!(
            moved(
                "https://api.example.com/*/users/*",
                false,
                "/v2/people",
                "/v1/users/7"
            ),
            "https://stage.example.com/v2/people?page=2"
        );
    }

    #[test]
    fn query_is_replaced_when_set() {
        let rule = RedirectRule {
            to_query: "?debug=1".into(),
            ..Default::default()
        };
        assert_eq!(
            apply(&rule, &original()).url(),
            "https://api.example.com/v1/users?debug=1"
        );
    }

    fn preview_of(rule: &RedirectRule, url: &str) -> String {
        preview(rule, url).unwrap()
    }

    #[test]
    fn preview_swaps_scheme_host_and_port() {
        let rule = RedirectRule {
            to_scheme: "http".into(),
            to_host: "localhost".into(),
            to_port: Some(3000),
            ..Default::default()
        };
        assert_eq!(
            preview_of(&rule, "https://api.example.com/v1/users?page=2"),
            "http://localhost:3000/v1/users?page=2"
        );
    }

    #[test]
    fn preview_drops_the_old_explicit_port_for_a_new_host() {
        let rule = RedirectRule {
            to_host: "stage.example.com".into(),
            ..Default::default()
        };
        assert_eq!(
            preview_of(&rule, "https://api.example.com:8443/v1/users"),
            "https://stage.example.com/v1/users"
        );
        // The same host keeps it.
        let rule = RedirectRule {
            to_path: "/v2".into(),
            ..Default::default()
        };
        assert_eq!(
            preview_of(&rule, "https://api.example.com:8443/v1/users"),
            "https://api.example.com:8443/v2"
        );
    }

    #[test]
    fn preview_moves_the_base_of_a_path_rule_and_keeps_the_rest() {
        let matcher = Matcher {
            url: "https://api.example.com/v1/*".into(),
            method: "ANY".into(),
            mode: MatchMode::Wildcard,
            include_subpaths: false,
        };
        let rule = RedirectRule {
            matcher,
            to_path: "/v2/".into(),
            ..Default::default()
        };
        assert_eq!(
            preview_of(&rule, "https://api.example.com/v1/users/7?x=1"),
            "https://api.example.com/v2/users/7?x=1"
        );
    }

    #[test]
    fn preview_replaces_the_query() {
        let rule = RedirectRule {
            to_query: "?debug=1".into(),
            ..Default::default()
        };
        assert_eq!(
            preview_of(&rule, "https://api.example.com/v1/users?page=2"),
            "https://api.example.com/v1/users?debug=1"
        );
    }

    #[test]
    fn preview_of_an_empty_rule_changes_nothing() {
        let rule = RedirectRule::default();
        assert_eq!(
            preview_of(&rule, "https://api.example.com:8443/v1/users?page=2"),
            "https://api.example.com:8443/v1/users?page=2"
        );
        assert_eq!(
            preview_of(&rule, "wss://api.example.com/socket"),
            "https://api.example.com/socket"
        );
    }

    #[test]
    fn preview_of_something_that_is_not_an_absolute_url_is_an_error() {
        let rule = RedirectRule::default();
        for url in [
            "",
            "/v1/users",
            "api.example.com/v1",
            "ftp://example.com/",
            "http://",
            "not a url",
        ] {
            assert!(preview(&rule, url).is_err(), "{url:?} should be refused");
        }
    }

    #[test]
    fn default_ports_are_left_out_of_the_authority() {
        let target = Target {
            scheme: "https".into(),
            host: "a.example.com".into(),
            port: Some(443),
            path: "/".into(),
            query: None,
        };
        assert_eq!(target.authority(), "a.example.com");
        assert_eq!(target.url(), "https://a.example.com/");
    }
}
