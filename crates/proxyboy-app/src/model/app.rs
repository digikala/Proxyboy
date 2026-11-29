//! `AppModel`: ported from `src/store/app.ts` and `src/store/mcp.ts`. The proxy's
//! status, the rules and settings, and the MCP endpoint's status; changes an agent makes
//! come in through `apply_change` (app.ts `onExternalChange`).

use gpui::{Context, EventEmitter, Task};
use proxyboy_core::{Rules, Settings};
use proxyboy_host::mcp::{Change, McpPrefs, McpStatus};
use proxyboy_host::ProxyStatus;

use crate::bridge;

#[derive(Default)]
pub struct AppModel {
    pub status: Option<ProxyStatus>,
    pub rules: Option<Rules>,
    pub settings: Option<Settings>,
    /// mcp.ts `status`: the saved preferences and whether the endpoint runs. None until
    /// loaded from the host.
    pub mcp: Option<McpStatus>,
    /// Set by the `--mock` traffic of WP22.
    #[allow(dead_code)]
    pub is_mock: bool,
}

/// What app.ts hands to `useUi.showToast`; the frame shows it (WP7).
#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    Toast(String),
}

impl EventEmitter<AppEvent> for AppModel {}

// The views of later packages call what main does not.
#[allow(dead_code)]
impl AppModel {
    /// Fails with the engine's message; the caller decides what the user sees (App.tsx
    /// shows "Could not reach the proxy engine").
    pub fn load(&mut self, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let host = bridge::host(cx);
        let (status, rules, settings) = (host.get_status(), host.get_rules(), host.get_settings());
        cx.spawn(async move |this, cx| {
            let (status, rules, settings) = futures::try_join!(status, rules, settings)?;
            let _ = this.update(cx, |app, cx| {
                app.status = Some(status);
                app.rules = Some(rules);
                app.settings = Some(settings);
                cx.notify();
            });
            Ok(())
        })
    }

    pub fn refresh_status(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let status = bridge::host(cx).get_status();
        cx.spawn(async move |this, cx| {
            // As in app.ts, a failed refresh leaves the last status on screen.
            let Ok(status) = status.await else { return };
            let _ = this.update(cx, |app, cx| {
                app.status = Some(status);
                cx.notify();
            });
        })
    }

    /// Resolves to an error only when the save failed and the rules could not be read
    /// back either (app.ts: the `getRules` of the catch rejects `saveRules`).
    pub fn save_rules(&mut self, rules: Rules, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        // Optimistic: the dialogs edit a copy and expect the list to update at once.
        self.rules = Some(rules.clone());
        cx.notify();
        let saved = bridge::host(cx).save_rules(rules);
        cx.spawn(async move |this, cx| match saved.await {
            Ok(status) => {
                let _ = this.update(cx, |app, cx| {
                    app.status = Some(status);
                    cx.notify();
                });
                Ok(())
            }
            Err(error) => {
                let Ok(rules) = this.update(cx, |_, cx| {
                    cx.emit(AppEvent::Toast(format!("Could not save rules: {error}")));
                    bridge::host(cx).get_rules()
                }) else {
                    return Ok(());
                };
                let rules = rules.await?;
                let _ = this.update(cx, |app, cx| {
                    app.rules = Some(rules);
                    cx.notify();
                });
                Ok(())
            }
        })
    }

    pub fn save_settings(&mut self, settings: Settings, cx: &mut Context<Self>) -> Task<()> {
        let saved = bridge::host(cx).save_settings(settings.clone());
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |app, cx| match saved {
                Ok(status) => {
                    app.settings = Some(settings);
                    app.status = Some(status);
                    cx.notify();
                }
                Err(error) => cx.emit(AppEvent::Toast(format!("Could not save settings: {error}"))),
            });
        })
    }

    pub fn set_capturing(&mut self, capturing: bool, cx: &mut Context<Self>) {
        bridge::host(cx).set_capturing(capturing);
        if let Some(status) = &mut self.status {
            status.engine.capturing = capturing;
            cx.notify();
        }
    }

    /// mcp.ts `load`.
    pub fn load_mcp(&mut self, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let status = bridge::host(cx).get_mcp_status();
        cx.spawn(async move |this, cx| {
            let status = status.await?;
            let _ = this.update(cx, |app, cx| {
                app.mcp = Some(status);
                cx.notify();
            });
            Ok(())
        })
    }

    /// mcp.ts `savePrefs`: saves the preferences; the host starts or stops the endpoint to
    /// match. Resolves to the new status, whose `error` says when the port could not be
    /// opened. Fails with the host's message when the preferences themselves are not
    /// usable.
    pub fn save_mcp_prefs(
        &mut self,
        prefs: McpPrefs,
        cx: &mut Context<Self>,
    ) -> Task<Result<McpStatus, String>> {
        let saved = bridge::host(cx).save_mcp_prefs(prefs);
        cx.spawn(async move |this, cx| {
            let status = saved.await?;
            let _ = this.update(cx, |app, cx| {
                app.mcp = Some(status.clone());
                cx.notify();
            });
            Ok(status)
        })
    }

    /// An agent connected over MCP changes rules and capture too. Without this the window
    /// would show stale rules, and its next save would overwrite the agent's.
    pub fn apply_change(&mut self, change: Change, cx: &mut Context<Self>) {
        match change {
            Change::Rules { rules, status } => {
                self.rules = Some(rules);
                self.status = Some(status);
            }
            Change::Capturing(capturing) => match &mut self.status {
                Some(status) => status.engine.capturing = capturing,
                None => return,
            },
        }
        cx.notify();
    }
}

/// mcp.ts: the command that adds the endpoint to Claude Code; other agents take the
/// address alone.
#[allow(dead_code)]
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
