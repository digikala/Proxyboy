//! The rules: the definitions of a mock, a redirect, a script and an exposed port.
//!
//! The serde shapes are the contract with the UI (`src/lib/types.ts`).

pub mod matcher;
pub mod mock;
pub mod path_target;
pub mod redirect;

use matcher::{CompiledMatcher, Matcher};
use path_target::{HostSpec, PathTarget};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MockTarget {
    /// `managed` files live in the app's own folder and are edited in the built-in editor.
    File {
        path: String,
        #[serde(default)]
        managed: bool,
    },
    Directory {
        path: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub matcher: Matcher,
    #[serde(default)]
    pub delay_ms: u64,
    pub target: MockTarget,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RedirectRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub matcher: Matcher,
    /// Empty fields keep the value of the original request.
    pub to_scheme: String,
    pub to_host: String,
    pub to_port: Option<u16>,
    /// The new path. When the rule's URL covers everything below a path (it ends in `*`,
    /// or includes subpaths), this replaces that path and the rest of the request's path
    /// is kept: `/v1/*` with `/v2/` sends `/v1/users` to `/v2/users`. Otherwise it
    /// replaces the whole path.
    pub to_path: String,
    /// The new query string, replacing the whole original one.
    pub to_query: String,
    pub preserve_host: bool,
}

/// Header a client sends to pick one of an exposed port's extra targets,
/// unless the rule names its own.
pub const DEFAULT_TARGET_HEADER: &str = "X-Proxyboy-Target";

/// One more remote server reachable through an exposed port's local port.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExposedTarget {
    /// The header value that selects this target. The host is used when empty.
    pub name: String,
    pub host: String,
    pub port: u16,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExposedPort {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub local_port: u16,
    /// The default remote server: used when the request does not select another one.
    pub remote_host: String,
    pub remote_port: u16,
    pub preserve_host: bool,
    pub force_ssl: bool,
    /// Request header that selects one of `targets`. Empty means [`DEFAULT_TARGET_HEADER`].
    pub target_header: String,
    /// Further remote servers served on the same local port.
    pub targets: Vec<ExposedTarget>,
    /// Serve any server: the request names it at the front of its path, as in
    /// `http://<this Mac>:<localPort>/https://api.example.com/v1/users` (or
    /// `/api.example.com/v1/users` for short). `remoteHost` and `targets` are not used.
    pub any_domain: bool,
    /// Only this Mac and devices paired through the QR code in the app may use the port;
    /// every other address gets 403.
    pub paired_only: bool,
}

/// The remote server chosen for one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub scheme: &'static str,
    pub host: String,
    pub port: u16,
}

/// What a request on an exposed port asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// One of the proxy's own pages, such as `/pair` or `/trace`.
    Internal { path: String },
    Server {
        remote: Remote,
        /// The path to ask the server for.
        path: String,
        /// Set when the server was named in the path: that part of the path, as sent.
        prefix: Option<String>,
    },
}

impl ExposedPort {
    /// Whether the rule has what it needs to listen: a port and somewhere to send requests.
    pub fn is_servable(&self) -> bool {
        self.local_port != 0 && (self.any_domain || !self.remote_host.trim().is_empty())
    }

    /// The proxy's pages are served under `/proxyboy.gate/` where a device needs them: to
    /// pair, and to send trace lines through the one address it knows.
    pub fn serves_internal_pages(&self) -> bool {
        self.any_domain || self.paired_only
    }

    /// Finds out what a request asks for from its selector header and its path.
    pub fn route(&self, header_value: Option<&str>, path: &str) -> Result<Route, String> {
        let named = if self.serves_internal_pages() {
            path_target::split(path)
        } else {
            PathTarget::None
        };
        if let PathTarget::Internal { path } = named {
            return Ok(Route::Internal { path });
        }
        if !self.any_domain {
            return self.select(header_value).map(|remote| Route::Server {
                remote,
                path: path.to_string(),
                prefix: None,
            });
        }
        // With the header, the whole path is the server's own.
        let wanted = header_value.map(str::trim).unwrap_or("");
        if !wanted.is_empty() {
            let spec = path_target::parse_host_spec(wanted).ok_or_else(|| {
                format!(
                    "The {} header must name a server such as api.example.com, not \"{wanted}\"",
                    self.target_header_name()
                )
            })?;
            return Ok(Route::Server {
                remote: self.resolve(spec),
                path: path.to_string(),
                prefix: None,
            });
        }
        match named {
            PathTarget::Server { spec, prefix, path } => Ok(Route::Server { remote: self.resolve(spec), path, prefix: Some(prefix) }),
            _ => Err(format!(
                "Port {} takes the server from the start of the path, and {path} does not start with one. Send https://api.example.com/v1/users as /https://api.example.com/v1/users",
                self.local_port
            )),
        }
    }

    /// Fills in what the client left out. A bare host means HTTPS; with a port and no
    /// scheme, the port decides as it does for the rule's other servers.
    fn resolve(&self, spec: HostSpec) -> Remote {
        let (scheme, port) = match (spec.scheme, spec.port) {
            (Some("https"), port) => ("https", port.unwrap_or(443)),
            (Some(_), port) => ("http", port.unwrap_or(80)),
            (None, None) => ("https", 443),
            (None, Some(port)) => (self.scheme_for(port), port),
        };
        Remote {
            scheme,
            host: spec.host,
            port,
        }
    }

    /// TLS is used for port 443, or when forced.
    fn scheme_for(&self, port: u16) -> &'static str {
        if port == 443 || self.force_ssl {
            "https"
        } else {
            "http"
        }
    }

    pub fn upstream_scheme(&self) -> &'static str {
        self.scheme_for(self.remote_port)
    }

    /// The selector header this rule asks for, as messages name it.
    pub fn target_header_name(&self) -> &str {
        match self.target_header.trim() {
            "" => DEFAULT_TARGET_HEADER,
            name => name,
        }
    }

    pub fn default_remote(&self) -> Remote {
        Remote {
            scheme: self.upstream_scheme(),
            host: self.remote_host.trim().to_string(),
            port: self.remote_port,
        }
    }

    /// Extra targets that are usable (have a host and a port).
    fn usable_targets(&self) -> impl Iterator<Item = &ExposedTarget> {
        self.targets
            .iter()
            .filter(|t| !t.host.trim().is_empty() && t.port != 0)
    }

    /// Every remote server this rule is set up to send to, the default first. None for
    /// an any-domain rule, whose servers are only known request by request.
    pub fn remotes(&self) -> Vec<Remote> {
        if self.any_domain {
            return Vec::new();
        }
        let mut all = vec![self.default_remote()];
        all.extend(self.usable_targets().map(|t| Remote {
            scheme: self.scheme_for(t.port),
            host: t.host.trim().to_string(),
            port: t.port,
        }));
        all
    }

    /// Picks the remote server for a request from the value of its selector header.
    /// No header (or an empty one) means the default. A value that matches nothing is an
    /// error: silently using the default would send the request to the wrong server.
    pub fn select(&self, header_value: Option<&str>) -> Result<Remote, String> {
        let wanted = header_value.map(str::trim).unwrap_or("");
        if wanted.is_empty() || wanted.eq_ignore_ascii_case(self.remote_host.trim()) {
            return Ok(self.default_remote());
        }
        for target in self.usable_targets() {
            let name = target.name.trim();
            if (!name.is_empty() && wanted.eq_ignore_ascii_case(name))
                || wanted.eq_ignore_ascii_case(target.host.trim())
            {
                return Ok(Remote {
                    scheme: self.scheme_for(target.port),
                    host: target.host.trim().to_string(),
                    port: target.port,
                });
            }
        }
        let mut known: Vec<&str> = vec![self.remote_host.trim()];
        known.extend(self.usable_targets().map(|t| {
            if t.name.trim().is_empty() {
                t.host.trim()
            } else {
                t.name.trim()
            }
        }));
        Err(format!(
            "No target \"{wanted}\" on port {}. The {} header accepts: {}",
            self.local_port,
            self.target_header_name(),
            known.join(", ")
        ))
    }
}

/// A script: JavaScript that can change matching requests and responses.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub matcher: Matcher,
    /// Call `onRequest` before the request is sent.
    pub run_on_request: bool,
    /// Call `onResponse` before the response goes back to the client.
    pub run_on_response: bool,
    /// Answer without the server: do not contact it, `onResponse` builds the whole response.
    pub answer_without_server: bool,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    pub mocks_enabled: bool,
    pub mocks: Vec<MockRule>,
    pub redirects_enabled: bool,
    pub redirects: Vec<RedirectRule>,
    pub exposed_ports_enabled: bool,
    pub exposed_ports: Vec<ExposedPort>,
    pub scripts_enabled: bool,
    pub scripts: Vec<ScriptRule>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            mocks_enabled: true,
            mocks: Vec::new(),
            redirects_enabled: true,
            redirects: Vec::new(),
            exposed_ports_enabled: true,
            exposed_ports: Vec::new(),
            scripts_enabled: true,
            scripts: Vec::new(),
        }
    }
}

/// Enabled rules with their matchers compiled, in priority order.
#[derive(Clone, Debug, Default)]
pub struct CompiledRules {
    mocks: Vec<(CompiledMatcher, MockRule)>,
    redirects: Vec<(CompiledMatcher, RedirectRule)>,
    scripts: Vec<(CompiledMatcher, std::sync::Arc<ScriptRule>)>,
}

impl CompiledRules {
    pub fn new(rules: &Rules) -> Self {
        let mocks = if rules.mocks_enabled {
            rules
                .mocks
                .iter()
                .filter(|r| r.enabled)
                .map(|r| (CompiledMatcher::new(&r.matcher), r.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let redirects = if rules.redirects_enabled {
            rules
                .redirects
                .iter()
                .filter(|r| r.enabled)
                .map(|r| (CompiledMatcher::new(&r.matcher), r.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let scripts = if rules.scripts_enabled {
            rules
                .scripts
                .iter()
                // A script with nothing to run would only slow its requests down.
                .filter(|r| {
                    r.enabled && (r.run_on_request || r.run_on_response || r.answer_without_server)
                })
                .map(|r| {
                    (
                        CompiledMatcher::new(&r.matcher),
                        std::sync::Arc::new(r.clone()),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            mocks,
            redirects,
            scripts,
        }
    }

    /// First enabled mock matching any of the candidate URLs, with the index
    /// of the URL it matched.
    pub fn find_mock(&self, method: &str, urls: &[&str]) -> Option<(&MockRule, usize)> {
        self.mocks.iter().find_map(|(m, rule)| {
            urls.iter()
                .position(|url| m.matches(method, url))
                .map(|index| (rule, index))
        })
    }

    /// First enabled script matching any of the candidate URLs.
    pub fn find_script(&self, method: &str, urls: &[&str]) -> Option<std::sync::Arc<ScriptRule>> {
        self.scripts
            .iter()
            .find(|(m, _)| urls.iter().any(|url| m.matches(method, url)))
            .map(|(_, rule)| std::sync::Arc::clone(rule))
    }

    /// First enabled redirect matching any of the candidate URLs.
    pub fn find_redirect(&self, method: &str, urls: &[&str]) -> Option<&RedirectRule> {
        self.redirects
            .iter()
            .find(|(m, _)| urls.iter().any(|url| m.matches(method, url)))
            .map(|(_, rule)| rule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matcher::MatchMode;

    fn local(id: &str, url: &str, enabled: bool) -> MockRule {
        MockRule {
            id: id.into(),
            name: id.into(),
            enabled,
            matcher: Matcher {
                url: url.into(),
                method: "ANY".into(),
                mode: MatchMode::Wildcard,
                include_subpaths: false,
            },
            delay_ms: 0,
            target: MockTarget::File {
                path: "/tmp/x.json".into(),
                managed: false,
            },
        }
    }

    #[test]
    fn first_enabled_match_wins() {
        let rules = Rules {
            mocks: vec![
                local("off", "https://a.example.com/*", false),
                local("first", "https://a.example.com/*", true),
                local("second", "https://a.example.com/x", true),
            ],
            ..Rules::default()
        };
        let compiled = CompiledRules::new(&rules);
        assert_eq!(
            compiled
                .find_mock("GET", &["https://a.example.com/x"])
                .unwrap()
                .0
                .id,
            "first"
        );
        // The caller learns which of its URLs matched.
        assert_eq!(
            compiled
                .find_mock(
                    "GET",
                    &["http://localhost:4000/x", "https://a.example.com/x"]
                )
                .unwrap()
                .1,
            1
        );
    }

    #[test]
    fn disabled_tool_matches_nothing() {
        let rules = Rules {
            mocks_enabled: false,
            mocks: vec![local("a", "https://a.example.com/*", true)],
            ..Rules::default()
        };
        assert!(CompiledRules::new(&rules)
            .find_mock("GET", &["https://a.example.com/x"])
            .is_none());
    }

    fn multi_target_rule() -> ExposedPort {
        ExposedPort {
            id: "r".into(),
            name: "r".into(),
            enabled: true,
            local_port: 4004,
            remote_host: "api.example.com".into(),
            remote_port: 443,
            targets: vec![
                ExposedTarget {
                    name: "search".into(),
                    host: "search.example.com".into(),
                    port: 443,
                },
                ExposedTarget {
                    name: String::new(),
                    host: "local.example.com".into(),
                    port: 8080,
                },
                ExposedTarget {
                    name: "unfinished".into(),
                    host: "  ".into(),
                    port: 443,
                },
            ],
            ..ExposedPort::default()
        }
    }

    #[test]
    fn requests_without_the_header_go_to_the_default_remote() {
        let rule = multi_target_rule();
        let default = Remote {
            scheme: "https",
            host: "api.example.com".into(),
            port: 443,
        };
        assert_eq!(rule.select(None), Ok(default.clone()));
        assert_eq!(rule.select(Some("  ")), Ok(default.clone()));
        assert_eq!(rule.select(Some("API.example.com")), Ok(default));
    }

    #[test]
    fn header_value_selects_a_target_by_name_or_host() {
        let rule = multi_target_rule();
        assert_eq!(
            rule.select(Some("Search")),
            Ok(Remote {
                scheme: "https",
                host: "search.example.com".into(),
                port: 443
            })
        );
        assert_eq!(
            rule.select(Some("search.example.com")).unwrap().host,
            "search.example.com"
        );
        // No name given: the host itself is the selector. Port 8080 means plain HTTP.
        assert_eq!(
            rule.select(Some("local.example.com")),
            Ok(Remote {
                scheme: "http",
                host: "local.example.com".into(),
                port: 8080
            })
        );
    }

    #[test]
    fn unknown_selector_is_an_error_that_lists_the_choices() {
        let message = multi_target_rule().select(Some("serach")).unwrap_err();
        assert_eq!(message, "No target \"serach\" on port 4004. The X-Proxyboy-Target header accepts: api.example.com, search, local.example.com");
        // A target without a host cannot be selected.
        assert!(multi_target_rule().select(Some("unfinished")).is_err());
    }

    #[test]
    fn custom_header_name_and_forced_tls_apply_to_every_target() {
        let rule = ExposedPort {
            target_header: " X-Backend ".into(),
            force_ssl: true,
            ..multi_target_rule()
        };
        assert_eq!(rule.target_header_name(), "X-Backend");
        assert_eq!(
            rule.select(Some("local.example.com")).unwrap().scheme,
            "https"
        );
        assert_eq!(rule.remotes().len(), 3);
    }

    fn any_domain_rule() -> ExposedPort {
        ExposedPort {
            id: "any".into(),
            name: "any".into(),
            enabled: true,
            local_port: 8888,
            any_domain: true,
            paired_only: true,
            ..ExposedPort::default()
        }
    }

    fn routed(
        rule: &ExposedPort,
        header: Option<&str>,
        path: &str,
    ) -> (Remote, String, Option<String>) {
        match rule.route(header, path) {
            Ok(Route::Server {
                remote,
                path,
                prefix,
            }) => (remote, path, prefix),
            other => panic!("{path} should reach a server, got {other:?}"),
        }
    }

    #[test]
    fn an_any_domain_rule_takes_the_server_from_the_path() {
        let rule = any_domain_rule();
        assert!(rule.is_servable(), "no remote host is needed");
        assert!(rule.remotes().is_empty());

        let https = |host: &str| Remote {
            scheme: "https",
            host: host.into(),
            port: 443,
        };
        assert_eq!(
            routed(&rule, None, "/api.example.com/v1/users"),
            (
                https("api.example.com"),
                "/v1/users".into(),
                Some("/api.example.com".into())
            )
        );
        assert_eq!(
            routed(&rule, None, "/https://api.example.com/v1"),
            (
                https("api.example.com"),
                "/v1".into(),
                Some("/https://api.example.com".into())
            )
        );
        assert_eq!(
            routed(&rule, None, "/http://legacy.example.com/ping").0,
            Remote {
                scheme: "http",
                host: "legacy.example.com".into(),
                port: 80
            }
        );
        // A port without a scheme: plain HTTP unless it is 443, like the rule's fixed servers.
        assert_eq!(
            routed(&rule, None, "/localhost:3000/health").0,
            Remote {
                scheme: "http",
                host: "localhost".into(),
                port: 3000
            }
        );
        assert_eq!(
            routed(&rule, None, "/api.example.com:443/x").0,
            https("api.example.com")
        );
        assert_eq!(
            routed(&rule, None, "/https://api.example.com:8443/x").0,
            Remote {
                scheme: "https",
                host: "api.example.com".into(),
                port: 8443
            }
        );
    }

    #[test]
    fn an_any_domain_rule_explains_a_path_without_a_server() {
        let message = any_domain_rule().route(None, "/v1/users").unwrap_err();
        assert!(message.starts_with("Port 8888 takes the server from the start of the path, and /v1/users does not start with one."), "{message}");
    }

    #[test]
    fn the_header_names_any_server_on_an_any_domain_rule() {
        let rule = any_domain_rule();
        // The path is then the server's own, so there is no prefix to give back.
        assert_eq!(
            routed(&rule, Some("api.example.com"), "/v1/users"),
            (
                Remote {
                    scheme: "https",
                    host: "api.example.com".into(),
                    port: 443
                },
                "/v1/users".into(),
                None
            )
        );
        assert_eq!(
            routed(&rule, Some("http://localhost:3000"), "/x").0,
            Remote {
                scheme: "http",
                host: "localhost".into(),
                port: 3000
            }
        );
        assert!(rule
            .route(Some("not a host"), "/x")
            .unwrap_err()
            .contains("X-Proxyboy-Target header must name a server"));
    }

    #[test]
    fn a_default_rule_takes_the_default_selector_header() {
        assert_eq!(
            multi_target_rule().target_header_name(),
            DEFAULT_TARGET_HEADER
        );
        assert_eq!(DEFAULT_TARGET_HEADER, "X-Proxyboy-Target");
    }

    #[test]
    fn the_proxys_pages_are_served_where_a_device_needs_them() {
        assert_eq!(
            any_domain_rule().route(None, "/proxyboy.gate/pair"),
            Ok(Route::Internal {
                path: "/pair".into()
            })
        );
        // A fixed-server rule that wants pairing needs the pair page too.
        let paired = ExposedPort {
            paired_only: true,
            ..multi_target_rule()
        };
        assert_eq!(
            paired.route(None, "/proxyboy.gate/trace"),
            Ok(Route::Internal {
                path: "/trace".into()
            })
        );
        // Without either switch the path belongs to the server, as before.
        let plain = multi_target_rule();
        assert_eq!(
            routed(&plain, None, "/proxyboy.gate/pair"),
            (
                Remote {
                    scheme: "https",
                    host: "api.example.com".into(),
                    port: 443
                },
                "/proxyboy.gate/pair".into(),
                None
            )
        );
        assert_eq!(
            routed(&plain, Some("search"), "/api.other.com/x").0.host,
            "search.example.com"
        );
        assert!(plain.route(Some("serach"), "/x").is_err());
    }

    #[test]
    fn a_rule_without_a_server_cannot_listen() {
        assert!(!ExposedPort {
            local_port: 4000,
            ..ExposedPort::default()
        }
        .is_servable());
        assert!(
            !ExposedPort {
                any_domain: true,
                ..ExposedPort::default()
            }
            .is_servable(),
            "a port is still needed"
        );
        assert!(multi_target_rule().is_servable());
    }

    #[test]
    fn rules_round_trip_through_the_ui_json_shape() {
        let json = r#"{
            "mocksEnabled": true,
            "mocks": [{"id":"a","name":"A","enabled":true,
                "matcher":{"url":"https://a.example.com/*","method":"GET","mode":"wildcard","includeSubpaths":false},
                "delayMs":500,"target":{"kind":"file","path":"/tmp/a.json","managed":true}}],
            "redirectsEnabled": true,
            "redirects": [{"id":"b","name":"B","enabled":true,
                "matcher":{"url":"x","method":"ANY","mode":"regex","includeSubpaths":false},
                "toScheme":"https","toHost":"stage.example.com","toPort":null,"toPath":"","toQuery":"","preserveHost":false}],
            "exposedPortsEnabled": false,
            "exposedPorts": [{"id":"c","name":"C","enabled":true,"localPort":4000,"remoteHost":"stage.example.com","remotePort":443,"preserveHost":false,"forceSsl":false}]
        }"#;
        let rules: Rules = serde_json::from_str(json).unwrap();
        assert_eq!(rules.mocks[0].delay_ms, 500);
        assert_eq!(
            rules.mocks[0].target,
            MockTarget::File {
                path: "/tmp/a.json".into(),
                managed: true
            }
        );
        assert_eq!(rules.redirects[0].to_port, None);
        assert_eq!(rules.exposed_ports[0].upstream_scheme(), "https");
        // A file without scripts loads with them switched on and empty.
        assert!(rules.scripts_enabled && rules.scripts.is_empty());
        // An exposed port without these fields has no extra targets and the default header.
        assert!(rules.exposed_ports[0].targets.is_empty());
        assert_eq!(
            rules.exposed_ports[0].target_header_name(),
            DEFAULT_TARGET_HEADER
        );
        // Without these fields a port serves its one host to everyone.
        assert!(!rules.exposed_ports[0].any_domain && !rules.exposed_ports[0].paired_only);
        let again: Rules = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
        assert_eq!(again, rules);
    }

    /// A rules.json with every tool in use and switched off, and a script that answers
    /// without the server.
    const RULES: &str = r#"{
  "mocksEnabled": false,
  "mocks": [
    {
      "id": "a1",
      "name": "Users",
      "enabled": true,
      "matcher": { "url": "https://api.example.com/users*", "method": "GET", "mode": "wildcard", "includeSubpaths": false },
      "delayMs": 250,
      "target": { "kind": "file", "path": "/data/mocks/a1.json", "managed": true }
    }
  ],
  "redirectsEnabled": false,
  "redirects": [
    {
      "id": "b2",
      "name": "To staging",
      "enabled": false,
      "matcher": { "url": "https://api.example.com/*", "method": "ANY", "mode": "wildcard", "includeSubpaths": true },
      "toScheme": "https",
      "toHost": "staging.example.com",
      "toPort": 8443,
      "toPath": "/v2/",
      "toQuery": "",
      "preserveHost": true
    }
  ],
  "exposedPortsEnabled": false,
  "exposedPorts": [
    {
      "id": "c3",
      "name": "Phone",
      "enabled": true,
      "localPort": 8888,
      "remoteHost": "api.example.com",
      "remotePort": 443,
      "preserveHost": false,
      "forceSsl": true,
      "targetHeader": "X-Backend",
      "targets": [{ "name": "search", "host": "search.example.com", "port": 443 }],
      "anyDomain": false,
      "pairedOnly": true
    }
  ],
  "scriptsEnabled": false,
  "scripts": [
    {
      "id": "d4",
      "name": "Fake checkout",
      "enabled": true,
      "matcher": { "url": "https://api.example.com/checkout", "method": "POST", "mode": "wildcard", "includeSubpaths": false },
      "runOnRequest": false,
      "runOnResponse": true,
      "answerWithoutServer": true,
      "code": "async function onResponse(c, u, q, r) { return r; }"
    }
  ]
}"#;

    #[test]
    fn a_full_rules_file_loads_and_is_written_back_under_the_same_names() {
        let rules: Rules = serde_json::from_str(RULES).unwrap();

        assert!(
            !rules.mocks_enabled
                && !rules.redirects_enabled
                && !rules.exposed_ports_enabled
                && !rules.scripts_enabled
        );

        let mock = &rules.mocks[0];
        assert_eq!(
            (
                mock.id.as_str(),
                mock.name.as_str(),
                mock.enabled,
                mock.delay_ms
            ),
            ("a1", "Users", true, 250)
        );
        assert_eq!(
            mock.matcher,
            Matcher {
                url: "https://api.example.com/users*".into(),
                method: "GET".into(),
                mode: MatchMode::Wildcard,
                include_subpaths: false
            }
        );
        assert_eq!(
            mock.target,
            MockTarget::File {
                path: "/data/mocks/a1.json".into(),
                managed: true
            }
        );

        let redirect = &rules.redirects[0];
        assert_eq!(
            (
                redirect.id.as_str(),
                redirect.name.as_str(),
                redirect.enabled
            ),
            ("b2", "To staging", false)
        );
        assert!(redirect.matcher.include_subpaths);
        assert_eq!(
            (
                redirect.to_scheme.as_str(),
                redirect.to_host.as_str(),
                redirect.to_port
            ),
            ("https", "staging.example.com", Some(8443))
        );
        assert_eq!(
            (
                redirect.to_path.as_str(),
                redirect.to_query.as_str(),
                redirect.preserve_host
            ),
            ("/v2/", "", true)
        );

        let port = &rules.exposed_ports[0];
        assert_eq!(
            (
                port.id.as_str(),
                port.name.as_str(),
                port.enabled,
                port.local_port
            ),
            ("c3", "Phone", true, 8888)
        );
        assert_eq!(
            (
                port.remote_host.as_str(),
                port.remote_port,
                port.preserve_host,
                port.force_ssl
            ),
            ("api.example.com", 443, false, true)
        );
        assert_eq!(port.target_header, "X-Backend");
        assert_eq!(
            port.targets,
            [ExposedTarget {
                name: "search".into(),
                host: "search.example.com".into(),
                port: 443
            }]
        );
        assert!(!port.any_domain && port.paired_only);

        let script = &rules.scripts[0];
        assert_eq!(
            (script.id.as_str(), script.name.as_str(), script.enabled),
            ("d4", "Fake checkout", true)
        );
        assert_eq!(script.matcher.method, "POST");
        assert!(!script.run_on_request && script.run_on_response && script.answer_without_server);
        assert_eq!(
            script.code,
            "async function onResponse(c, u, q, r) { return r; }"
        );

        // Saved again, the file uses the same names, and reads back the same.
        let saved = serde_json::to_string_pretty(&rules).unwrap();
        for name in [
            "\"mocksEnabled\"",
            "\"mocks\"",
            "\"redirectsEnabled\"",
            "\"redirects\"",
            "\"exposedPortsEnabled\"",
            "\"exposedPorts\"",
            "\"scriptsEnabled\"",
            "\"scripts\"",
            "\"answerWithoutServer\"",
        ] {
            assert!(saved.contains(name), "{name} missing from {saved}");
        }
        assert_eq!(serde_json::from_str::<Rules>(&saved).unwrap(), rules);
    }
}
