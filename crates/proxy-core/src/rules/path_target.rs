//! Reads the server a request is meant for out of its path.
//!
//! A exposed port in "any domain" mode has no fixed remote server. The client puts
//! the real address in front of the path instead:
//!
//! - `/https://api.example.com/v1/users` and `/http://legacy.example.com/ping`
//! - `/api.example.com/v1/users`, short for the `https://` form
//! - `/localhost:3000/health`, where the port decides between HTTP and HTTPS
//!
//! Paths are handled as the client sent them, without decoding, so the part after the
//! server reaches it byte for byte.

use crate::pipeline::is_internal_host;

/// A server named in a path or a header: `host`, `host:port` or `scheme://host[:port]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSpec {
    /// `None` when the client left the scheme out.
    pub scheme: Option<&'static str>,
    /// Lower case, without brackets for IPv6 literals.
    pub host: String,
    pub port: Option<u16>,
}

/// What the front of a request path names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathTarget {
    /// The proxy's own pages: `/proxyboy.gate/trace` is the page `/trace`.
    Internal { path: String },
    Server {
        spec: HostSpec,
        /// The part of the path that named the server, exactly as sent (`/api.example.com`).
        prefix: String,
        /// The path for the server itself. Never empty.
        path: String,
    },
    /// The path does not start with a server name.
    None,
}

/// Splits a request path into the server it names and the path meant for that server.
pub fn split(path: &str) -> PathTarget {
    let start = path.len() - path.trim_start_matches('/').len();
    let body = &path[start..];

    let (scheme, after_scheme) = match strip_scheme(body) {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, body),
    };
    let authority_end = after_scheme.find('/').unwrap_or(after_scheme.len());
    let authority = after_scheme[..authority_end]
        .replace("%3A", ":")
        .replace("%3a", ":");
    let Some((host, port)) = split_authority(&authority) else {
        return PathTarget::None;
    };

    // Without a scheme, an ordinary first segment ("/v1/users") must not be taken for a host.
    let looks_like_a_host =
        host.contains('.') || host.contains(':') || host == "localhost" || port.is_some();
    if scheme.is_none() && !looks_like_a_host {
        return PathTarget::None;
    }

    let prefix_end = path.len() - after_scheme.len() + authority_end;
    let rest = match &path[prefix_end..] {
        "" => "/".to_string(),
        rest => rest.to_string(),
    };
    if is_internal_host(&host) {
        return PathTarget::Internal { path: rest };
    }
    PathTarget::Server {
        spec: HostSpec { scheme, host, port },
        prefix: path[..prefix_end].to_string(),
        path: rest,
    }
}

/// Reads `host`, `host:port` or `scheme://host[:port]`; anything after the host is ignored.
pub fn parse_host_spec(text: &str) -> Option<HostSpec> {
    let text = text.trim();
    let (scheme, rest) = match strip_scheme(text) {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, text),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = split_authority(authority)?;
    Some(HostSpec { scheme, host, port })
}

/// The path prefix that names a server: the inverse of [`split`].
pub fn prefix_for(scheme: &str, host: &str, port: Option<u16>) -> String {
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = port.filter(|port| *port != default_port);
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    match (scheme, port) {
        // The short form means HTTPS on the default port, the usual case.
        ("https", None) => format!("/{host}"),
        (_, None) => format!("/{scheme}://{host}"),
        (_, Some(port)) => format!("/{scheme}://{host}:{port}"),
    }
}

/// Removes `http:` or `https:` and the slashes after it. A client that tidies paths
/// turns `//` into `/`, so one slash is enough.
fn strip_scheme(text: &str) -> Option<(&'static str, &str)> {
    for (scheme, name) in [
        ("https", "https:"),
        ("http", "http:"),
        ("https", "https%3A"),
        ("http", "http%3A"),
    ] {
        let Some(head) = text.get(..name.len()) else {
            continue;
        };
        if !head.eq_ignore_ascii_case(name) {
            continue;
        }
        let rest = &text[name.len()..];
        let after_slashes = rest.trim_start_matches('/');
        if after_slashes.len() < rest.len() {
            return Some((scheme, after_slashes));
        }
    }
    None
}

/// Splits `host[:port]` and checks that the host could be one. IPv6 literals need brackets.
fn split_authority(authority: &str) -> Option<(String, Option<u16>)> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host.is_empty()
            || !host
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
        {
            return None;
        }
        (host, tail)
    } else {
        let (host, tail) = match authority.find(':') {
            Some(colon) => authority.split_at(colon),
            None => (authority, ""),
        };
        let valid = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.contains("..");
        if !valid {
            return None;
        }
        (host, tail)
    };
    let port = match port {
        "" => None,
        port => Some(
            port.strip_prefix(':')?
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)?,
        ),
    };
    Some((host.to_ascii_lowercase(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(path: &str) -> (Option<&'static str>, String, Option<u16>, String, String) {
        match split(path) {
            PathTarget::Server { spec, prefix, path } => {
                (spec.scheme, spec.host, spec.port, prefix, path)
            }
            other => panic!("{path} should name a server, got {other:?}"),
        }
    }

    #[test]
    fn the_first_segment_names_the_server() {
        assert_eq!(
            server("/api.example.com/v1/users"),
            (
                None,
                "api.example.com".into(),
                None,
                "/api.example.com".into(),
                "/v1/users".into()
            )
        );
        assert_eq!(
            server("/API.Example.com"),
            (
                None,
                "api.example.com".into(),
                None,
                "/API.Example.com".into(),
                "/".into()
            )
        );
        assert_eq!(
            server("/https://api.example.com/v1"),
            (
                Some("https"),
                "api.example.com".into(),
                None,
                "/https://api.example.com".into(),
                "/v1".into()
            )
        );
        assert_eq!(
            server("/http://legacy.example.com/ping"),
            (
                Some("http"),
                "legacy.example.com".into(),
                None,
                "/http://legacy.example.com".into(),
                "/ping".into()
            )
        );
        // With a scheme, a name without a dot is a host too (an intranet machine).
        assert_eq!(server("/http://buildbox/status").1, "buildbox");
    }

    #[test]
    fn an_explicit_scheme_survives_a_collapsed_slash() {
        assert_eq!(
            server("/https:/api.example.com/v1"),
            (
                Some("https"),
                "api.example.com".into(),
                None,
                "/https:/api.example.com".into(),
                "/v1".into()
            )
        );
        assert_eq!(server("/HTTP%3A//legacy.example.com/a").0, Some("http"));
        // A base URL ending in a slash doubles the first one.
        assert_eq!(
            server("//api.example.com/v1"),
            (
                None,
                "api.example.com".into(),
                None,
                "//api.example.com".into(),
                "/v1".into()
            )
        );
    }

    #[test]
    fn ports_ip_literals_localhost_and_encoded_colons() {
        assert_eq!(
            server("/localhost:3000/health"),
            (
                None,
                "localhost".into(),
                Some(3000),
                "/localhost:3000".into(),
                "/health".into()
            )
        );
        assert_eq!(server("/localhost/health").1, "localhost");
        assert_eq!(server("/10.0.2.2:8080/x").2, Some(8080));
        assert_eq!(
            server("/api.example.com%3A8443/x"),
            (
                None,
                "api.example.com".into(),
                Some(8443),
                "/api.example.com%3A8443".into(),
                "/x".into()
            )
        );
        assert_eq!(
            server("/http://[::1]:8080/x"),
            (
                Some("http"),
                "::1".into(),
                Some(8080),
                "/http://[::1]:8080".into(),
                "/x".into()
            )
        );
        // The rest is passed on exactly as sent.
        assert_eq!(server("/api.example.com/a%20b//c/").4, "/a%20b//c/");
    }

    #[test]
    fn segments_that_are_not_hosts_are_not_targets() {
        for path in [
            "/",
            "",
            "/v1/users",
            "/health",
            "/user@example.com/x",
            "/api.example.com:0/x",
            "/api.example.com:port/x",
            "/.hidden/x",
            "/a..b/x",
            "/https://",
            "/sp ace.com/x",
        ] {
            assert_eq!(split(path), PathTarget::None, "{path}");
        }
    }

    #[test]
    fn proxyboy_gate_is_internal() {
        assert_eq!(
            split("/proxyboy.gate/trace"),
            PathTarget::Internal {
                path: "/trace".into()
            }
        );
        assert_eq!(
            split("/proxyboy.gate"),
            PathTarget::Internal { path: "/".into() }
        );
        assert_eq!(
            split("/http://Proxyboy.Gate/pair"),
            PathTarget::Internal {
                path: "/pair".into()
            }
        );
    }

    #[test]
    fn header_values_may_carry_a_scheme_and_a_port() {
        assert_eq!(
            parse_host_spec(" api.example.com "),
            Some(HostSpec {
                scheme: None,
                host: "api.example.com".into(),
                port: None
            })
        );
        assert_eq!(
            parse_host_spec("http://localhost:3000/ignored"),
            Some(HostSpec {
                scheme: Some("http"),
                host: "localhost".into(),
                port: Some(3000)
            })
        );
        assert_eq!(parse_host_spec("not a host"), None);
        assert_eq!(parse_host_spec(""), None);
    }

    #[test]
    fn prefix_for_round_trips() {
        for (scheme, host, port) in [
            ("https", "api.example.com", None),
            ("https", "api.example.com", Some(8443)),
            ("http", "legacy.example.com", None),
            ("http", "localhost", Some(3000)),
            ("http", "::1", Some(8080)),
        ] {
            let prefix = prefix_for(scheme, host, port);
            let (found_scheme, found_host, found_port, found_prefix, rest) =
                server(&format!("{prefix}/x"));
            assert_eq!(
                (
                    found_scheme.unwrap_or("https"),
                    found_host.as_str(),
                    found_port
                ),
                (scheme, host, port),
                "{prefix}"
            );
            assert_eq!((found_prefix, rest.as_str()), (prefix, "/x"));
        }
        assert_eq!(
            prefix_for("https", "api.example.com", Some(443)),
            "/api.example.com"
        );
        assert_eq!(
            prefix_for("http", "legacy.example.com", Some(80)),
            "/http://legacy.example.com"
        );
    }
}
