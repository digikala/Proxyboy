//! The settings draft of `src/features/connect/useSettingsDraft.ts`: everything on Connect
//! that applies on Save. The engine settings and the skip list (one file, and saving them
//! may restart the proxy), the update preferences (a file of their own) and the port of
//! the AI agents' endpoint (another). The form, its rules and what changed are here; the
//! screen (`mod.rs`) runs the save, which needs the entities.

use proxyboy_core::Settings;
use proxyboy_host::mcp::McpStatus;
use proxyboy_host::update::UpdatePrefs;

pub use proxyboy_host::mcp::DEFAULT_PORT as DEFAULT_MCP_PORT;

/// What the fields show. Numbers are 0 while their field is empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsForm {
    pub port: u64,
    pub max_flows: u64,
    pub allow_lan: bool,
    pub ignore_upstream_cert_errors: bool,
    pub accept_trace_lines: bool,
    /// The skip list as typed: one host per line.
    pub skip: String,
    pub endpoint: String,
    pub auto_check: bool,
    pub mcp_port: u64,
}

/// `Number(value.replace(/\D/g, '')) || 0`: the digits typed, as a number.
pub fn digits(value: &str) -> u64 {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        0
    } else {
        // More digits than a number holds: as large as it gets, clamped later anyway.
        digits.parse().unwrap_or(u64::MAX)
    }
}

/// `value={n || ''}`: what a number field shows.
pub fn shown(number: u64) -> String {
    if number == 0 {
        String::new()
    } else {
        number.to_string()
    }
}

fn skip_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

// The old settings dialog's rules: a port in range, at least 100 flows, an agents' port
// that falls back to the default when empty.
pub fn clamp_port(port: u64) -> u16 {
    port.clamp(1, 65535) as u16
}

pub fn agents_port(port: u64) -> u16 {
    clamp_port(if port == 0 {
        DEFAULT_MCP_PORT as u64
    } else {
        port
    })
}

pub fn engine_of(form: &SettingsForm, saved: &Settings) -> Settings {
    // What the form does not hold stays as saved.
    let mut next = saved.clone();
    next.port = clamp_port(form.port);
    next.max_flows = usize::try_from(form.max_flows.max(100)).unwrap_or(usize::MAX);
    next.allow_lan = form.allow_lan;
    next.ignore_upstream_cert_errors = form.ignore_upstream_cert_errors;
    next.accept_trace_lines = form.accept_trace_lines;
    next.ssl_exclude = skip_lines(&form.skip);
    next
}

fn same_engine(a: &Settings, b: &Settings) -> bool {
    a.port == b.port
        && a.max_flows == b.max_flows
        && a.allow_lan == b.allow_lan
        && a.ignore_upstream_cert_errors == b.ignore_upstream_cert_errors
        && a.accept_trace_lines == b.accept_trace_lines
        && a.ssl_exclude.join("\n") == b.ssl_exclude.join("\n")
}

/// What is saved, as the fields show it. None until the settings are loaded.
pub fn saved_form(
    settings: Option<&Settings>,
    update_prefs: Option<&UpdatePrefs>,
    mcp: Option<&McpStatus>,
) -> Option<SettingsForm> {
    let settings = settings?;
    Some(SettingsForm {
        port: settings.port.into(),
        max_flows: settings.max_flows as u64,
        allow_lan: settings.allow_lan,
        ignore_upstream_cert_errors: settings.ignore_upstream_cert_errors,
        accept_trace_lines: settings.accept_trace_lines,
        skip: settings.ssl_exclude.join("\n"),
        endpoint: update_prefs
            .map(|prefs| prefs.endpoint.clone())
            .unwrap_or_default(),
        auto_check: update_prefs.is_none_or(|prefs| prefs.auto_check),
        mcp_port: mcp.map_or(DEFAULT_MCP_PORT, |mcp| mcp.port).into(),
    })
}

/// Which files the draft would change, and whether saving restarts the proxy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub engine: bool,
    pub update: bool,
    pub mcp: bool,
    /// A new port or network access.
    pub restarts: bool,
}

impl Changes {
    pub fn dirty(self) -> bool {
        self.engine || self.update || self.mcp
    }
}

pub fn changes(
    draft: Option<&SettingsForm>,
    settings: Option<&Settings>,
    update_prefs: Option<&UpdatePrefs>,
    mcp: Option<&McpStatus>,
) -> Changes {
    let Some(draft) = draft else {
        return Changes::default();
    };
    let engine =
        settings.is_some_and(|settings| !same_engine(&engine_of(draft, settings), settings));
    let update = update_prefs.is_none_or(|prefs| {
        draft.endpoint.trim() != prefs.endpoint || draft.auto_check != prefs.auto_check
    });
    let mcp = agents_port(draft.mcp_port) != mcp.map_or(DEFAULT_MCP_PORT, |mcp| mcp.port);
    let restarts = settings.is_some_and(|settings| {
        clamp_port(draft.port) != settings.port || draft.allow_lan != settings.allow_lan
    });
    Changes {
        engine,
        update,
        mcp,
        restarts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs() -> UpdatePrefs {
        UpdatePrefs {
            endpoint: "https://updates.test/latest".into(),
            auto_check: true,
        }
    }

    fn mcp(port: u16) -> McpStatus {
        McpStatus {
            enabled: false,
            port,
            running: false,
            url: format!("http://127.0.0.1:{port}/mcp"),
            error: None,
        }
    }

    fn form(settings: &Settings) -> SettingsForm {
        saved_form(Some(settings), Some(&prefs()), Some(&mcp(9191))).unwrap()
    }

    #[test]
    fn numbers_are_the_digits_typed() {
        assert_eq!(digits("90a9-0"), 9090);
        assert_eq!(digits(""), 0);
        assert_eq!(digits("x"), 0);
        assert_eq!(digits("007"), 7);
        assert_eq!(shown(0), "");
        assert_eq!(shown(7), "7");
    }

    #[test]
    fn ports_stay_in_range_and_the_agents_port_falls_back() {
        assert_eq!(clamp_port(0), 1);
        assert_eq!(clamp_port(70000), 65535);
        assert_eq!(agents_port(0), 9191);
        assert_eq!(agents_port(4000), 4000);
    }

    #[test]
    fn the_engine_settings_take_the_form_with_the_old_rules() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.port = 0;
        typed.max_flows = 5;
        typed.skip = " a.test \n\n*.b.test\n".into();
        let next = engine_of(&typed, &saved);
        assert_eq!(next.port, 1);
        assert_eq!(next.max_flows, 100);
        assert_eq!(next.ssl_exclude, ["a.test", "*.b.test"]);
    }

    #[test]
    fn nothing_is_dirty_without_a_draft_or_with_the_saved_values() {
        let saved = Settings::default();
        let none = changes(None, Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert!(!none.dirty());
        let same = form(&saved);
        let unchanged = changes(Some(&same), Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert_eq!(unchanged, Changes::default());
    }

    #[test]
    fn blank_lines_and_spaces_in_the_skip_list_are_no_change() {
        let saved = Settings {
            ssl_exclude: vec!["a.test".into()],
            ..Settings::default()
        };
        let mut typed = form(&saved);
        typed.skip = "  a.test\n\n".into();
        assert!(!changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).dirty());
        typed.skip = "a.test\nb.test".into();
        let changed = changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert!(changed.engine && !changed.restarts);
    }

    #[test]
    fn a_new_port_or_network_access_restarts_the_proxy() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.allow_lan = !saved.allow_lan;
        assert!(changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).restarts);
        let mut typed = form(&saved);
        typed.max_flows = 500;
        let changed = changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191)));
        assert!(changed.engine && !changed.restarts);
    }

    #[test]
    fn the_update_address_is_compared_trimmed() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.endpoint = "  https://updates.test/latest ".into();
        assert!(!changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).update);
        typed.auto_check = false;
        assert!(changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).update);
        // Not loaded: anything in the draft is a change.
        let typed = form(&saved);
        assert!(changes(Some(&typed), Some(&saved), None, Some(&mcp(9191))).update);
    }

    #[test]
    fn an_empty_agents_port_is_the_default() {
        let saved = Settings::default();
        let mut typed = form(&saved);
        typed.mcp_port = 0;
        assert!(!changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).mcp);
        typed.mcp_port = 9192;
        assert!(changes(Some(&typed), Some(&saved), Some(&prefs()), Some(&mcp(9191))).mcp);
    }

    #[test]
    fn the_saved_form_waits_for_the_settings() {
        assert_eq!(saved_form(None, Some(&prefs()), None), None);
        let form = saved_form(Some(&Settings::default()), None, None).unwrap();
        assert_eq!(form.endpoint, "");
        assert!(form.auto_check);
        assert_eq!(form.mcp_port, 9191);
    }
}
