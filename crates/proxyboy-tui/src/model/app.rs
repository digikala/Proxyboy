//! `AppModel`: ported from `crates/proxyboy-app/src/model/app.rs` (app.ts and mcp.ts).
//! The proxy's status, the rules and settings, and the MCP endpoint's status. The host
//! calls of the app's methods (`load`, `refresh_status`, `save_rules` …) are `host.rs`
//! calls in the terminal (WP2); what their answers change is `Model::apply_host` in
//! `model/mod.rs`, and what an agent changes comes in through `apply_change`.

use proxyboy_core::{Rules, Settings};
use proxyboy_host::mcp::{Change, McpStatus};
use proxyboy_host::ProxyStatus;

#[derive(Default)]
pub struct AppModel {
    pub status: Option<ProxyStatus>,
    pub rules: Option<Rules>,
    pub settings: Option<Settings>,
    /// mcp.ts `status`: the saved preferences and whether the endpoint runs. None until
    /// loaded from the host.
    pub mcp: Option<McpStatus>,
    /// Set by the `--mock` traffic (WP2).
    pub is_mock: bool,
}

impl AppModel {
    /// `save_rules` is optimistic: the dialogs edit a copy and expect the list to update
    /// at once, before the host answers.
    #[must_use]
    pub fn set_rules(&mut self, rules: Rules) -> bool {
        self.rules = Some(rules);
        true
    }

    /// The window's own side of `set_capturing`; the host is told by `host.rs`.
    #[must_use]
    pub fn set_capturing(&mut self, capturing: bool) -> bool {
        match &mut self.status {
            Some(status) => {
                status.engine.capturing = capturing;
                true
            }
            None => false,
        }
    }

    /// An agent connected over MCP changes rules and capture too. Without this the window
    /// would show stale rules, and its next save would overwrite the agent's.
    #[must_use]
    pub fn apply_change(&mut self, change: Change) -> bool {
        match change {
            Change::Rules { rules, status } => {
                self.rules = Some(rules);
                self.status = Some(status);
                true
            }
            Change::Capturing(capturing) => self.set_capturing(capturing),
        }
    }
}

/// mcp.ts: the command that adds the endpoint to Claude Code; other agents take the
/// address alone.
pub fn claude_code_command(url: &str) -> String {
    format!("claude mcp add --transport http proxyboy {url}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_command_names_the_endpoint() {
        assert_eq!(
            claude_code_command("http://127.0.0.1:9191/mcp"),
            "claude mcp add --transport http proxyboy http://127.0.0.1:9191/mcp"
        );
    }
}
