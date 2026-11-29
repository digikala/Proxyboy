//! What an exposed port says about itself, and what is wrong with a draft.
//! Port of `src/features/expose/exposeParts.ts`.

use super::networks::network_name;
use super::platform::THIS_MACHINE;
use proxyboy_core::rules::{ExposedPort, ExposedTarget, DEFAULT_TARGET_HEADER};
use proxyboy_core::{ExposedListenerStatus, Network};
use std::collections::HashSet;

/// The header that picks one of a port's domains when the rule names none: `X-Proxyboy-Target`.
pub const DEFAULT_SELECTOR_HEADER: &str = DEFAULT_TARGET_HEADER;

/// Where an app on the other side of an exposed port sends its trace lines. The engine
/// serves `/proxyboy.gate/trace`.
pub const TRACE_PATH: &str = "/proxyboy.gate/trace";

/// The port offered for a first paired-only port, or the next one nothing else uses.
pub const FIRST_PORT: u16 = 8888;

/// What a port reaches: the three ways of the "Reaches" control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    One,
    Several,
    Any,
}

/// The mode a saved rule is in: any host, a header picking among several, or one host.
pub fn reach_of(rule: &ExposedPort) -> Reach {
    if rule.any_domain {
        Reach::Any
    } else if !rule.targets.is_empty() {
        Reach::Several
    } else {
        Reach::One
    }
}

/// Accepts a host name or a pasted URL. A port written in the text ("host:8080") wins
/// over the port field, so pasting an address does not silently keep the old port.
pub fn parse_host(value: &str, port: u16) -> (String, u16) {
    let trimmed = value.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let authority = without_scheme.split('/').next().unwrap_or("");
    if let Some((host, digits)) = authority.rsplit_once(':') {
        if (1..=5).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
            return (
                host.to_string(),
                digits.parse::<u32>().unwrap_or(0).min(65535) as u16,
            );
        }
    }
    (authority.to_string(), port)
}

/// A port typed in a field: digits only, never past the last port there is.
pub fn port_of(text: &str) -> u16 {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_start_matches('0');
    if digits.len() > 5 {
        return 65535;
    }
    digits.parse::<u32>().unwrap_or(0).min(65535) as u16
}

/// The rule as it is saved: hosts taken out of pasted URLs, empty domain rows dropped,
/// the header name trimmed. Every request on an any-host port names its own server, so
/// the settings that only make sense for a fixed server are switched off with it.
pub fn normalize_expose(rule: &ExposedPort) -> ExposedPort {
    if rule.any_domain {
        return ExposedPort {
            preserve_host: false,
            force_ssl: false,
            ..rule.clone()
        };
    }
    let (remote_host, remote_port) = parse_host(&rule.remote_host, rule.remote_port);
    let targets: Vec<ExposedTarget> = rule
        .targets
        .iter()
        .map(|t| {
            let (host, port) = parse_host(&t.host, t.port);
            ExposedTarget {
                name: t.name.trim().to_string(),
                host,
                port,
            }
        })
        .filter(|t| !t.name.is_empty() || !t.host.is_empty())
        .collect();
    ExposedPort {
        remote_host,
        remote_port,
        target_header: rule.target_header.trim().to_string(),
        targets,
        ..rule.clone()
    }
}

/// Why the draft cannot be saved, in a sentence for a toast; None when it can. The old exposed port dialog's checks, in its order.
pub fn expose_problem(
    draft: &ExposedPort,
    others: &[ExposedPort],
    proxy_port: Option<u16>,
) -> Option<String> {
    if draft.local_port < 1 {
        return Some("Ports must be between 1 and 65535".to_string());
    }
    if Some(draft.local_port) == proxy_port {
        return Some(format!(
            "Port {} is used by the proxy itself",
            draft.local_port
        ));
    }
    if others
        .iter()
        .any(|o| o.id != draft.id && o.enabled && o.local_port == draft.local_port)
    {
        return Some(format!(
            "Another exposed port already listens on {}",
            draft.local_port
        ));
    }
    if draft.any_domain {
        return None;
    }

    let rule = normalize_expose(draft);
    if rule.remote_host.is_empty() {
        return Some("Enter the remote host".to_string());
    }
    if rule.remote_port < 1 {
        return Some("Ports must be between 1 and 65535".to_string());
    }
    if !rule
        .target_header
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+.^_`|~-".contains(c))
    {
        return Some("The header name may only contain letters, digits and dashes".to_string());
    }
    if rule.targets.iter().any(|t| t.host.is_empty()) {
        return Some("Every extra domain needs a host".to_string());
    }
    if rule.targets.iter().any(|t| t.port < 1) {
        return Some("Ports must be between 1 and 65535".to_string());
    }
    let selectors: Vec<String> = std::iter::once(rule.remote_host.clone())
        .chain(rule.targets.iter().map(|t| {
            if t.name.is_empty() {
                t.host.clone()
            } else {
                t.name.clone()
            }
        }))
        .map(|v| v.to_lowercase())
        .collect();
    let duplicate = selectors
        .iter()
        .enumerate()
        .find(|(i, v)| selectors.iter().position(|w| w == *v) != Some(*i))
        .map(|(_, v)| v);
    duplicate.map(|v| format!("\"{v}\" is used twice; each header value must pick one domain"))
}

/// `legacy.shop.test`, with the port only when it is not the scheme's usual one.
fn host_line(host: &str, port: u16) -> String {
    if host.trim().is_empty() {
        return "a host".to_string();
    }
    if port == 443 || port == 80 {
        host.trim().to_string()
    } else {
        format!("{}:{port}", host.trim())
    }
}

/// What the port reaches, in a few words: `any host`, `api.shop.test + 2 by header`, `legacy.shop.test`.
pub fn reach_line(rule: &ExposedPort) -> String {
    if rule.any_domain {
        return "any host".to_string();
    }
    // Rows still being filled in do not count yet.
    let extra = rule
        .targets
        .iter()
        .filter(|t| !t.name.trim().is_empty() || !t.host.trim().is_empty())
        .count();
    let host = host_line(&rule.remote_host, rule.remote_port);
    if extra > 0 {
        format!("{host} + {extra} by header")
    } else {
        host
    }
}

/// The second line of a port in the list: what it reaches and who may use it.
pub fn row_line(rule: &ExposedPort) -> String {
    if rule.paired_only {
        format!("{} · paired only", reach_line(rule))
    } else {
        reach_line(rule)
    }
}

/// The hint under the local port: where it listens, each address with its network.
pub fn listen_hint(networks: &[Network], port: u16) -> String {
    let local = format!("localhost:{port}");
    let lan: Vec<String> = networks
        .iter()
        .map(|n| format!("{}:{port} ({})", n.ip, network_name(n)))
        .collect();
    if lan.is_empty() {
        format!("Reachable on {THIS_MACHINE} only, at {local}. Allow phones and other devices in Settings.")
    } else {
        format!(
            "Reachable on {THIS_MACHINE} at {local} and from other devices at {}.",
            lan.join(", ")
        )
    }
}

/// What a port's listener says, for the list and the chip beside the title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortState {
    Off,
    Starting,
    Open,
    Warn(String),
    Err(String),
}

pub fn port_state(
    rule: &ExposedPort,
    tool_enabled: bool,
    listeners: &[ExposedListenerStatus],
) -> PortState {
    if !tool_enabled || !rule.enabled {
        return PortState::Off;
    }
    let Some(listener) = listeners.iter().find(|l| l.rule_id == rule.id) else {
        return PortState::Starting;
    };
    if let Some(error) = listener.error.as_ref().filter(|e| !e.is_empty()) {
        return PortState::Err(error.clone());
    }
    if let Some(warning) = listener.warning.as_ref().filter(|w| !w.is_empty()) {
        return PortState::Warn(warning.clone());
    }
    PortState::Open
}

/// The first port no exposed port and not the proxy uses, from `from` up (callers pass [`FIRST_PORT`]).
pub fn free_port(rules: &[ExposedPort], proxy_port: Option<u16>, from: u16) -> u16 {
    let taken: HashSet<u16> = proxy_port
        .into_iter()
        .chain(rules.iter().map(|r| r.local_port))
        .collect();
    let mut port = from;
    while taken.contains(&port) && port < u16::MAX {
        port += 1;
    }
    port
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> ExposedPort {
        ExposedPort {
            id: "a".into(),
            name: "Untitled".into(),
            enabled: true,
            local_port: 4000,
            remote_host: "api.shop.test".into(),
            remote_port: 443,
            ..ExposedPort::default()
        }
    }

    fn with(patch: impl FnOnce(&mut ExposedPort)) -> ExposedPort {
        let mut r = rule();
        patch(&mut r);
        r
    }

    fn target(name: &str, host: &str, port: u16) -> ExposedTarget {
        ExposedTarget {
            name: name.into(),
            host: host.into(),
            port,
        }
    }

    fn matches(problem: Option<String>, needle: &str) -> bool {
        problem.is_some_and(|p| p.contains(needle))
    }

    #[test]
    fn parse_host_takes_the_host_and_port_out_of_a_pasted_url() {
        assert_eq!(
            parse_host("https://stage.example.com:8443/v1/users", 443),
            ("stage.example.com".to_string(), 8443)
        );
        assert_eq!(
            parse_host(" stage.example.com ", 80),
            ("stage.example.com".to_string(), 80)
        );
    }

    #[test]
    fn reach_reads_the_mode_from_the_rule() {
        assert_eq!(
            reach_of(&with(|r| {
                r.any_domain = true;
                r.targets = vec![target("x", "y", 1)];
            })),
            Reach::Any
        );
        assert_eq!(
            reach_of(&with(|r| r.targets = vec![target("x", "y", 1)])),
            Reach::Several
        );
        assert_eq!(reach_of(&rule()), Reach::One);
    }

    #[test]
    fn reach_describes_a_port_as_the_list_does() {
        assert_eq!(
            row_line(&with(|r| {
                r.any_domain = true;
                r.paired_only = true;
            })),
            "any host · paired only"
        );
        assert_eq!(
            reach_line(&with(|r| r.targets = vec![
                target("a", "b.test", 443),
                target("c", "d.test", 443),
                target("", "", 443)
            ])),
            "api.shop.test + 2 by header"
        );
        assert_eq!(
            reach_line(&with(|r| {
                r.remote_host = "legacy.shop.test".into();
                r.remote_port = 8080;
            })),
            "legacy.shop.test:8080"
        );
    }

    #[test]
    fn expose_problem_refuses_the_proxy_port_and_a_port_another_one_listens_on() {
        assert!(matches(
            expose_problem(&with(|r| r.local_port = 9090), &[], Some(9090)),
            "proxy itself"
        ));
        let other = with(|r| r.id = "b".into());
        assert!(matches(
            expose_problem(&rule(), &[other], Some(9090)),
            "already listens on 4000"
        ));
        let off = with(|r| {
            r.id = "b".into();
            r.enabled = false;
        });
        assert_eq!(expose_problem(&rule(), &[off], Some(9090)), None);
        assert!(matches(
            expose_problem(&with(|r| r.local_port = 0), &[], Some(9090)),
            "between 1 and 65535"
        ));
    }

    #[test]
    fn expose_problem_needs_a_host_unless_the_port_reaches_any_host() {
        assert_eq!(
            expose_problem(&with(|r| r.remote_host = String::new()), &[], Some(9090)).as_deref(),
            Some("Enter the remote host")
        );
        assert_eq!(
            expose_problem(
                &with(|r| {
                    r.remote_host = String::new();
                    r.any_domain = true;
                }),
                &[],
                Some(9090)
            ),
            None
        );
    }

    #[test]
    fn expose_problem_checks_the_domain_table() {
        assert_eq!(
            expose_problem(
                &with(|r| r.targets = vec![target("x", "", 443)]),
                &[],
                Some(9090)
            )
            .as_deref(),
            Some("Every extra domain needs a host")
        );
        assert!(matches(
            expose_problem(
                &with(|r| r.targets = vec![target("API.shop.test", "b.test", 443)]),
                &[],
                Some(9090)
            ),
            "used twice"
        ));
        assert!(matches(
            expose_problem(&with(|r| r.target_header = "X Bad".into()), &[], Some(9090)),
            "header name"
        ));
    }

    #[test]
    fn normalize_expose_drops_empty_rows_and_switches_fixed_server_settings_off_for_any_host() {
        let n = normalize_expose(&with(|r| {
            r.targets = vec![
                target("", "", 443),
                target(" s ", "http://s.test:81/x", 443),
            ]
        }));
        assert_eq!(n.targets, vec![target("s", "s.test", 81)]);
        let any = normalize_expose(&with(|r| {
            r.any_domain = true;
            r.preserve_host = true;
            r.force_ssl = true;
        }));
        assert_eq!((any.preserve_host, any.force_ssl), (false, false));
    }

    #[test]
    fn free_port_skips_the_proxy_port_and_ports_in_use() {
        assert_eq!(
            free_port(&[with(|r| r.local_port = 8888)], Some(8889), FIRST_PORT),
            8890
        );
    }

    // exposeParts.ts has more than its test file covers; these pin the rest.
    #[test]
    fn port_of_keeps_digits_and_caps_at_the_last_port() {
        assert_eq!(port_of("80a80"), 8080);
        assert_eq!(port_of("999999999999"), 65535);
        assert_eq!(port_of(""), 0);
    }

    #[test]
    fn listen_hint_names_each_network() {
        use proxyboy_core::NetworkKind;
        assert_eq!(listen_hint(&[], 4000), format!("Reachable on {THIS_MACHINE} only, at localhost:4000. Allow phones and other devices in Settings."));
        let wifi = Network {
            ip: "192.168.1.5".into(),
            interface: "en0".into(),
            label: "Wi-Fi".into(),
            kind: NetworkKind::Wifi,
        };
        assert_eq!(listen_hint(&[wifi], 4000), format!("Reachable on {THIS_MACHINE} at localhost:4000 and from other devices at 192.168.1.5:4000 (Wi-Fi)."));
    }

    #[test]
    fn port_state_reads_the_listener() {
        let listener = |error: Option<&str>, warning: Option<&str>| ExposedListenerStatus {
            rule_id: "a".into(),
            local_port: 4000,
            error: error.map(Into::into),
            warning: warning.map(Into::into),
        };
        assert_eq!(port_state(&rule(), false, &[]), PortState::Off);
        assert_eq!(port_state(&rule(), true, &[]), PortState::Starting);
        assert_eq!(
            port_state(&rule(), true, &[listener(None, None)]),
            PortState::Open
        );
        assert_eq!(
            port_state(&rule(), true, &[listener(None, Some("w"))]),
            PortState::Warn("w".into())
        );
        assert_eq!(
            port_state(&rule(), true, &[listener(Some("e"), Some("w"))]),
            PortState::Err("e".into())
        );
    }
}
