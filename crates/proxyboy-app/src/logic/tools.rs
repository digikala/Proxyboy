//! What the rules of each tool say about themselves. Port of `src/features/tools.ts`.

use proxyboy_core::flow::FlowTag;
use proxyboy_core::rules::{ExposedPort, MockRule, MockTarget, RedirectRule, ScriptRule};
use proxyboy_core::{EngineStatus, FlowSummary, Rules};

/// The four tools whose rules act on a flow, by their verb.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleTool {
    Mock,
    Redirect,
    Script,
    Expose,
}

/// The verb shown for what the engine records on a flow.
pub fn tool_of_tag(tag: FlowTag) -> RuleTool {
    match tag {
        FlowTag::Mock => RuleTool::Mock,
        FlowTag::Redirect => RuleTool::Redirect,
        FlowTag::Script => RuleTool::Script,
        FlowTag::Expose => RuleTool::Expose,
    }
}

/// A rule of any tool, borrowed from the rule set.
#[derive(Clone, Copy, Debug)]
pub enum AnyRule<'a> {
    Mock(&'a MockRule),
    Redirect(&'a RedirectRule),
    Script(&'a ScriptRule),
    Expose(&'a ExposedPort),
}

impl AnyRule<'_> {
    pub fn tool(&self) -> RuleTool {
        match self {
            AnyRule::Mock(_) => RuleTool::Mock,
            AnyRule::Redirect(_) => RuleTool::Redirect,
            AnyRule::Script(_) => RuleTool::Script,
            AnyRule::Expose(_) => RuleTool::Expose,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            AnyRule::Mock(r) => &r.name,
            AnyRule::Redirect(r) => &r.name,
            AnyRule::Script(r) => &r.name,
            AnyRule::Expose(r) => &r.name,
        }
    }
}

/// New rules are saved as "Untitled"; that is no name.
pub fn has_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed != "Untitled"
}

/// What a rule is called on screen: its name when it was given one, otherwise what it matches.
pub fn rule_title(found: AnyRule) -> String {
    if has_name(found.name()) {
        return found.name().trim().to_string();
    }
    match found {
        AnyRule::Expose(r) => format!(":{}", r.local_port),
        AnyRule::Mock(r) => r.matcher.url.clone(),
        AnyRule::Redirect(r) => r.matcher.url.clone(),
        AnyRule::Script(r) => r.matcher.url.clone(),
    }
}

fn find_rule<'a>(rules: &'a Rules, tool: RuleTool, id: &str) -> Option<AnyRule<'a>> {
    match tool {
        RuleTool::Mock => rules.mocks.iter().find(|r| r.id == id).map(AnyRule::Mock),
        RuleTool::Redirect => rules
            .redirects
            .iter()
            .find(|r| r.id == id)
            .map(AnyRule::Redirect),
        RuleTool::Script => rules
            .scripts
            .iter()
            .find(|r| r.id == id)
            .map(AnyRule::Script),
        RuleTool::Expose => rules
            .exposed_ports
            .iter()
            .find(|r| r.id == id)
            .map(AnyRule::Expose),
    }
}

#[derive(Clone, Debug)]
pub struct AppliedRule<'a> {
    pub tool: RuleTool,
    pub rule_id: Option<String>,
    /// None when the rule has been deleted since, or the rules are not loaded yet.
    pub found: Option<AnyRule<'a>>,
}

/// The rules that touched a flow, in the order they did.
pub fn applied_rules<'a>(flow: &FlowSummary, rules: Option<&'a Rules>) -> Vec<AppliedRule<'a>> {
    flow.tags
        .iter()
        .enumerate()
        .map(|(index, tag)| {
            let tool = tool_of_tag(*tag);
            let rule_id = flow.rule_ids.get(index).cloned();
            let found = match (rules, &rule_id) {
                (Some(rules), Some(id)) => find_rule(rules, tool, id),
                _ => None,
            };
            AppliedRule {
                tool,
                rule_id,
                found,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivePort {
    pub port: u16,
    pub rule_id: String,
    /// Why the port could not open.
    pub error: Option<String>,
    /// The port is open but its requests will fail.
    pub warning: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveRules {
    pub mock: usize,
    pub redirect: usize,
    pub script: usize,
    pub ports: Vec<LivePort>,
}

/// What is switched on right now: a tool that is off as a whole has nothing live.
pub fn live_rules(rules: Option<&Rules>, status: Option<&EngineStatus>) -> LiveRules {
    let Some(rules) = rules else {
        return LiveRules::default();
    };
    let on = |enabled: bool, flags: Vec<bool>| {
        if enabled {
            flags.into_iter().filter(|f| *f).count()
        } else {
            0
        }
    };
    let listener =
        |id: &str| status.and_then(|s| s.exposed_listeners.iter().find(|l| l.rule_id == id));
    LiveRules {
        mock: on(
            rules.mocks_enabled,
            rules.mocks.iter().map(|r| r.enabled).collect(),
        ),
        redirect: on(
            rules.redirects_enabled,
            rules.redirects.iter().map(|r| r.enabled).collect(),
        ),
        script: on(
            rules.scripts_enabled,
            rules.scripts.iter().map(|r| r.enabled).collect(),
        ),
        ports: if rules.exposed_ports_enabled {
            rules
                .exposed_ports
                .iter()
                .filter(|r| r.enabled)
                .map(|r| LivePort {
                    port: r.local_port,
                    rule_id: r.id.clone(),
                    error: listener(&r.id).and_then(|l| l.error.clone()),
                    warning: listener(&r.id).and_then(|l| l.warning.clone()),
                })
                .collect()
        } else {
            Vec::new()
        },
    }
}

/// Where a redirect sends to, in a line: `http://localhost:3000`, or `(same host)/v2` when only the path changes.
pub fn redirect_target(rule: &RedirectRule) -> String {
    let scheme = if rule.to_scheme.is_empty() {
        String::new()
    } else {
        format!("{}://", rule.to_scheme)
    };
    let host = if rule.to_host.is_empty() {
        "(same host)"
    } else {
        rule.to_host.as_str()
    };
    // JS truthiness: a port of 0 is no port.
    let port = match rule.to_port {
        Some(p) if p != 0 => format!(":{p}"),
        _ => String::new(),
    };
    let query = if rule.to_query.is_empty() {
        String::new()
    } else {
        format!("?{}", rule.to_query)
    };
    format!("{scheme}{host}{port}{}{query}", rule.to_path)
}

/// What a mock answers with, in a word or two: the file's name, or the folder's with a slash.
pub fn mock_target(rule: &MockRule) -> String {
    let (path, directory) = match &rule.target {
        MockTarget::File { path, .. } => (path, false),
        MockTarget::Directory { path } => (path, true),
    };
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if directory {
        return if name.is_empty() {
            "a folder".to_string()
        } else {
            format!("{name}/")
        };
    }
    if name.is_empty() {
        "a new file".to_string()
    } else {
        name.to_string()
    }
}

/// A rule in one line, for the command field of its tool's screen: `api.shop.test/v1/home → home.json`.
pub fn rule_summary(found: AnyRule) -> String {
    match found {
        AnyRule::Mock(r) => format!("{} → {}", r.matcher.url, mock_target(r)),
        AnyRule::Redirect(r) => format!("{} → {}", r.matcher.url, redirect_target(r)),
        AnyRule::Script(r) => {
            if has_name(&r.name) {
                format!("{} with {}", r.matcher.url, r.name.trim())
            } else {
                r.matcher.url.clone()
            }
        }
        AnyRule::Expose(r) => format!(
            "{} → {}{}",
            r.local_port,
            if r.any_domain {
                "any host"
            } else {
                r.remote_host.as_str()
            },
            if r.paired_only { " · paired only" } else { "" }
        ),
    }
}

/// Looks a rule up by the tool it belongs to.
pub fn rule_of<'a>(
    rules: Option<&'a Rules>,
    tool: RuleTool,
    id: Option<&str>,
) -> Option<AnyRule<'a>> {
    match (rules, id) {
        (Some(rules), Some(id)) => find_rule(rules, tool, id),
        _ => None,
    }
}

// tools.ts has no test file; these pin the strings the screens show.
#[cfg(test)]
mod tests {
    use super::super::drafts::{
        new_exposed_port, new_mock_rule, new_redirect_rule, new_script_rule,
    };
    use super::*;

    fn rules() -> Rules {
        let mut mock = new_mock_rule("m1".into());
        mock.name = " Cart ".into();
        mock.matcher.url = "api.shop.test/v1/cart".into();
        mock.target = MockTarget::File {
            path: "/mocks/cart.json".into(),
            managed: true,
        };
        let mut redirect = new_redirect_rule("r1".into());
        redirect.matcher.url = "https://a.test/*".into();
        redirect.to_scheme = "http".into();
        redirect.to_host = "localhost".into();
        redirect.to_port = Some(3000);
        let mut script = new_script_rule("s1".into());
        script.matcher.url = "b.test/*".into();
        let mut port = new_exposed_port("e1".into());
        port.remote_host = "legacy.shop.test".into();
        port.paired_only = true;
        Rules {
            mocks: vec![mock],
            redirects: vec![redirect],
            scripts: vec![script],
            exposed_ports: vec![port],
            ..Rules::default()
        }
    }

    #[test]
    fn untitled_is_no_name() {
        assert!(!has_name("Untitled"));
        assert!(!has_name("  "));
        assert!(has_name("Cart"));
    }

    #[test]
    fn titles_and_summaries() {
        let rules = rules();
        let find = |tool, id| rule_of(Some(&rules), tool, Some(id)).unwrap();
        assert_eq!(rule_title(find(RuleTool::Mock, "m1")), "Cart");
        assert_eq!(
            rule_title(find(RuleTool::Redirect, "r1")),
            "https://a.test/*"
        );
        assert_eq!(rule_title(find(RuleTool::Expose, "e1")), ":4000");
        assert_eq!(
            rule_summary(find(RuleTool::Mock, "m1")),
            "api.shop.test/v1/cart → cart.json"
        );
        assert_eq!(
            rule_summary(find(RuleTool::Redirect, "r1")),
            "https://a.test/* → http://localhost:3000"
        );
        assert_eq!(rule_summary(find(RuleTool::Script, "s1")), "b.test/*");
        assert_eq!(
            rule_summary(find(RuleTool::Expose, "e1")),
            "4000 → legacy.shop.test · paired only"
        );
        assert!(rule_of(Some(&rules), RuleTool::Mock, Some("zz")).is_none());
        assert!(rule_of(None, RuleTool::Mock, Some("m1")).is_none());
    }

    #[test]
    fn targets_in_a_word_or_two() {
        let mut mock = new_mock_rule("m".into());
        assert_eq!(mock_target(&mock), "a new file");
        mock.target = MockTarget::Directory {
            path: "/mocks/api/".into(),
        };
        assert_eq!(mock_target(&mock), "api/");
        mock.target = MockTarget::Directory {
            path: String::new(),
        };
        assert_eq!(mock_target(&mock), "a folder");
        let mut redirect = new_redirect_rule("r".into());
        redirect.to_path = "/v2".into();
        assert_eq!(redirect_target(&redirect), "(same host)/v2");
        redirect.to_query = "a=1".into();
        assert_eq!(redirect_target(&redirect), "(same host)/v2?a=1");
    }

    #[test]
    fn applied_rules_follow_tags_and_ids() {
        let rules = rules();
        let mut flow = FlowSummary {
            id: 1,
            method: "GET".into(),
            url: String::new(),
            scheme: "https".into(),
            host: "h".into(),
            path: "/".into(),
            client: String::new(),
            client_addr: String::new(),
            status: None,
            state: proxyboy_core::flow::FlowState::Completed,
            started_at: 0,
            duration_ms: None,
            request_size: 0,
            response_size: None,
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: proxyboy_core::flow::FlowSource::Proxy,
            tags: Vec::new(),
            rule_ids: Vec::new(),
            is_websocket: false,
            error: None,
        };
        flow.touched_by(FlowTag::Script, "s1");
        flow.touched_by(FlowTag::Mock, "gone");
        let applied = applied_rules(&flow, Some(&rules));
        assert_eq!(applied.len(), 2);
        assert_eq!(applied[0].tool, RuleTool::Script);
        assert!(applied[0].found.is_some());
        assert!(applied[1].found.is_none());
        assert!(applied_rules(&flow, None).iter().all(|a| a.found.is_none()));
    }

    #[test]
    fn live_rules_count_what_is_on() {
        let mut rules = rules();
        rules.mocks.push({
            let mut off = new_mock_rule("m2".into());
            off.enabled = false;
            off
        });
        let live = live_rules(Some(&rules), None);
        assert_eq!((live.mock, live.redirect, live.script), (1, 1, 1));
        assert_eq!(
            live.ports,
            vec![LivePort {
                port: 4000,
                rule_id: "e1".into(),
                error: None,
                warning: None
            }]
        );
        rules.mocks_enabled = false;
        rules.exposed_ports_enabled = false;
        let live = live_rules(Some(&rules), None);
        assert_eq!(live.mock, 0);
        assert!(live.ports.is_empty());
        assert_eq!(live_rules(None, None), LiveRules::default());
    }
}
