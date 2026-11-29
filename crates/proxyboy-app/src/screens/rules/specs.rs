//! The `SPEC` of each rule tool (MockScreen.tsx, RedirectScreen.tsx,
//! ScriptingScreen.tsx, ExposeScreen.tsx): where its rules live in the saved rules, its
//! switch, and how a new rule starts.

use proxyboy_core::rules::{ExposedPort, MockRule, RedirectRule, ScriptRule};

use super::RuleToolSpec;
use crate::model::ui::{RuleToolView, ToolDraft};
use proxyboy_logic::drafts::{new_exposed_port, new_mock_rule, new_redirect_rule, new_script_rule};
use proxyboy_logic::expose_parts::free_port;
use proxyboy_logic::format::new_id;

pub const MOCK: RuleToolSpec<MockRule> = RuleToolSpec {
    tool: RuleToolView::Mock,
    list: |rules| &rules.mocks,
    with_list: |rules, mocks| rules.mocks = mocks,
    enabled: |rules| rules.mocks_enabled,
    with_enabled: |rules, enabled| rules.mocks_enabled = enabled,
    create: |_| new_mock_rule(new_id()),
    draft: |draft| match draft {
        ToolDraft::Mock { rule, .. } => Some(rule.clone()),
        _ => None,
    },
};

pub const REDIRECT: RuleToolSpec<RedirectRule> = RuleToolSpec {
    tool: RuleToolView::Redirect,
    list: |rules| &rules.redirects,
    with_list: |rules, redirects| rules.redirects = redirects,
    enabled: |rules| rules.redirects_enabled,
    with_enabled: |rules, enabled| rules.redirects_enabled = enabled,
    create: |_| new_redirect_rule(new_id()),
    draft: |draft| match draft {
        ToolDraft::Redirect { rule } => Some(rule.clone()),
        _ => None,
    },
};

pub const SCRIPT: RuleToolSpec<ScriptRule> = RuleToolSpec {
    tool: RuleToolView::Script,
    list: |rules| &rules.scripts,
    with_list: |rules, scripts| rules.scripts = scripts,
    enabled: |rules| rules.scripts_enabled,
    with_enabled: |rules, enabled| rules.scripts_enabled = enabled,
    create: |_| new_script_rule(new_id()),
    draft: |draft| match draft {
        ToolDraft::Script { rule } => Some(rule.clone()),
        _ => None,
    },
};

/// Rules saved by earlier versions lack the newer fields of a port: serde's defaults fill
/// them, as ExposeScreen.tsx's `list` does.
pub const EXPOSE: RuleToolSpec<ExposedPort> = RuleToolSpec {
    tool: RuleToolView::Expose,
    list: |rules| &rules.exposed_ports,
    with_list: |rules, ports| rules.exposed_ports = ports,
    enabled: |rules| rules.exposed_ports_enabled,
    with_enabled: |rules, enabled| rules.exposed_ports_enabled = enabled,
    // A new port starts on the first number from 4000 up that nothing else listens on,
    // so it can be saved as it is once it has a host.
    create: |app| {
        let rule = new_exposed_port(new_id());
        let ports = app
            .rules
            .as_ref()
            .map_or(&[][..], |rules| &rules.exposed_ports[..]);
        let proxy_port = app.settings.as_ref().map(|settings| settings.port);
        ExposedPort {
            local_port: free_port(ports, proxy_port, rule.local_port),
            ..rule
        }
    },
    draft: |_| None,
};
