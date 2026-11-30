//! Connect: how to point this Mac, phones, simulators and AI agents at Proxyboy, and the
//! settings. Port of `crates/proxyboy-app/src/screens/connect/mod.rs`
//! (ConnectScreen.tsx with `useDevices.ts`, `useSettingsDraft.ts` and the leave guard of
//! the rule screens). The cards act at once; the settings apply on Save (Ctrl+S, from
//! anywhere on the screen). What it shows is `cards`, laid out by `page`; what it keeps
//! is `model::connect`.
//!
//! The page is taller than the terminal and scrolls: the wheel, Up and Down or `j` and
//! `k` a row, PageUp and PageDown or Ctrl+D and Ctrl+U half a screen, Home and End or
//! `g` and `G` to the ends; a control that gets the focus is scrolled into view
//! (`widgets::reveal`), and a part asked for (`connect android`, `skip`, Ctrl+,) comes to
//! the top with its heading focused, as `bring_into_view` does. Tab walks the controls
//! in the page's order. Esc in a field leaves it for the part's heading; Esc elsewhere
//! goes back to capture, through the leave guard while the settings are unsaved (the
//! unsaved bar: Save, Discard, Stay).
//!
//! The certificate, system proxy, adb and simctl calls are `HostRequest`s; the answers
//! come back through `answered`. The system proxy switch turns the machine's proxy on
//! through `Core::set_system_proxy`, which keeps the backup that
//! `Host::restore_system_proxy_on_quit` puts back on quit.

mod cards;
mod page;

#[cfg(test)]
mod tests;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block as Frame_, BorderType, Borders, Paragraph};
use ratatui::Frame;

use proxyboy_host::mcp::McpPrefs;
use proxyboy_host::update::UpdatePrefs;
use proxyboy_logic::platform::THIS_MACHINE;
use proxyboy_logic::theme::parse_theme_choice;

use crate::actions::{self, Action};
use crate::model::app::claude_code_command;
use crate::model::connect::{
    agents_port, changes as draft_changes, digits, engine_of, saved_form, shown, Changes,
    CheckState, ConnectStop, Listed, RowState, SaveRun, SaveStep, SettingsForm, DEFAULT_MCP_PORT,
};
use crate::model::frame::Target;
use crate::model::ui::{ConnectPart, Dialog, View};
use crate::model::{Focus, Model, ScreenPart};
use crate::msg::{HostRequest, HostResult};
use crate::theme::Theme;
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::reveal::nearest;
use crate::widgets::{click, WidgetEvent};
use page::Kind;

/// The page the engine serves the root certificate on, for a phone whose traffic goes
/// through the proxy.
pub const CERTIFICATE_PAGE: &str = "http://proxyboy.gate/cert";

const NETWORK_SECURITY_CONFIG: &str = r#"<!-- res/xml/network_security_config.xml -->
<network-security-config>
  <debug-overrides>
    <trust-anchors>
      <certificates src="user" />
      <certificates src="system" />
    </trust-anchors>
  </debug-overrides>
</network-security-config>

<!-- AndroidManifest.xml -->
<application android:networkSecurityConfig="@xml/network_security_config" ...>"#;

/// The rows the unsaved bar takes above the page.
const BAR_ROWS: u16 = 3;

fn stop_focus(stop: ConnectStop) -> Focus {
    Focus::Screen(ScreenPart::ConnectStop(stop))
}

fn heading(part: ConnectPart) -> Focus {
    Focus::Screen(ScreenPart::Connect(part))
}

/// Whether `stop` has the keyboard.
pub(super) fn has(model: &Model, stop: ConnectStop) -> bool {
    model.focus == stop_focus(stop)
}

pub(super) fn heading_focused(model: &Model, part: ConnectPart) -> bool {
    model.focus == heading(part)
}

fn focused_stop(model: &Model) -> Option<ConnectStop> {
    match model.focus {
        Focus::Screen(ScreenPart::ConnectStop(stop)) => Some(stop),
        _ => None,
    }
}

// ---------------------------------------------------------------------------- reading

/// What is saved, as the fields show it. None until the settings are loaded.
fn saved(model: &Model) -> Option<SettingsForm> {
    saved_form(
        model.app.settings.as_ref(),
        model.update.prefs.as_ref(),
        model.app.mcp.as_ref(),
    )
}

/// The draft while there is one, else what is saved.
pub(super) fn form(model: &Model) -> Option<SettingsForm> {
    model.connect.draft.clone().or_else(|| saved(model))
}

pub(super) fn changes(model: &Model) -> Changes {
    draft_changes(
        model.connect.draft.as_ref(),
        model.app.settings.as_ref(),
        model.update.prefs.as_ref(),
        model.app.mcp.as_ref(),
    )
}

/// The proxy's address as a device would type it, and its port.
pub(super) fn address(model: &Model) -> (String, u16) {
    let status = model.app.status.as_ref().map(|status| &status.engine);
    let port = status.map_or(9090, |status| status.port);
    let ip = status
        .and_then(|status| status.addresses.first().cloned())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    (ip, port)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The status bar's sentence (`summary`).
pub fn status(model: &Model) -> String {
    let c = &model.connect;
    let set_up = c.android.list.as_ref().map_or(0, |list| {
        list.iter()
            .filter(|device| device.state == "device" && !device.proxy.is_empty())
            .count()
    }) + c.ios.list.as_ref().map_or(0, |list| {
        list.iter()
            .filter(|sim| c.done.installed.contains(&sim.udid))
            .count()
    });
    let system_proxy = model
        .app
        .status
        .as_ref()
        .is_some_and(|status| status.system_proxy_enabled);
    [
        c.ca.as_ref().map(|ca| {
            if ca.trusted_on_mac {
                "certificate trusted"
            } else {
                "certificate not trusted"
            }
            .to_string()
        }),
        // When it is on, the status bar says so itself, in signal.
        (!system_proxy).then(|| "system proxy off".to_string()),
        Some(format!("{} set up", plural(set_up, "device", "devices"))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The page's width at a terminal width: a column of air each side.
fn page_width(columns: u16) -> u16 {
    columns.saturating_sub(2).max(1)
}

fn page_of(model: &Model, theme: &Theme) -> page::Block {
    cards::build(model, theme, page_width(model.size.0))
}

/// The screen's tab stops in the order of the page: the unsaved bar's buttons, then
/// the controls card by card and group by group. A heading has the focus only when the
/// screen gave it (`tabIndex={-1}`); while it has, it stands before its part's controls
/// so Tab goes on from there.
pub fn stops(model: &Model) -> Vec<Focus> {
    let mut stops = Vec::new();
    if model.ui.pending_leave().is_some() {
        stops.extend(
            [
                ConnectStop::UnsavedSave,
                ConnectStop::UnsavedDiscard,
                ConnectStop::UnsavedStay,
            ]
            .map(stop_focus),
        );
    }
    let page = page_of(model, &Theme::dark());
    let order = page.order();
    let mut controls: Vec<Focus> = order.iter().copied().map(stop_focus).collect();
    if let Focus::Screen(ScreenPart::Connect(part)) = model.focus {
        let parts = [
            ConnectPart::Mac,
            ConnectPart::Android,
            ConnectPart::Ios,
            ConnectPart::Agents,
            ConnectPart::Settings,
            ConnectPart::Skip,
        ];
        let rank = |p: ConnectPart| parts.iter().position(|q| *q == p).unwrap_or(0);
        let at = order
            .iter()
            .position(|stop| stop.part().is_some_and(|p| rank(p) >= rank(part)))
            .unwrap_or(order.len());
        controls.insert(at, model.focus);
    }
    stops.extend(controls);
    stops
}

/// The app's tooltip of the control that has the focus, for the status bar: the
/// settings' checkboxes and limit, and the Android card's proxy button.
pub fn hint(model: &Model) -> Option<String> {
    let stop = focused_stop(model)?;
    let form = form(model);
    Some(match stop {
        ConnectStop::MaxFlows => "Older flows are dropped when the limit is reached".into(),
        ConnectStop::AllowLan => {
            format!("When off, only {THIS_MACHINE} can connect (emulators and simulators still can)")
        }
        ConnectStop::IgnoreCertErrors => {
            "For staging servers with self-signed certificates. Leave it off otherwise.".into()
        }
        ConnectStop::TraceLines => format!(
            "An app sends a trace line as one request to http://127.0.0.1:{}/trace, or through the proxy. Anyone who can use the proxy can send them.",
            match form.map_or(0, |f| f.port) {
                0 => 9090,
                port => port,
            }
        ),
        ConnectStop::AutoCheck => "Shortly after launch and every 6 hours. A new version is announced in the status bar, never in a pop-up.".into(),
        ConnectStop::AndroidProxy(i) => {
            let device = model.connect.android.list.as_ref()?.get(i)?;
            if device.proxy.is_empty() {
                let (ip, port) = address(model);
                format!("Points the device at {ip}:{port}")
            } else {
                format!("Proxy {}. Click to clear it.", device.proxy)
            }
        }
        _ => return None,
    })
}

/// Whether the keys are typing: a field, or the theme list while it is open.
pub fn typing(model: &Model) -> bool {
    if model.ui.view != View::Connect {
        return false;
    }
    model.connect.theme.open || focused_stop(model).is_some_and(ConnectStop::is_field)
}

// ---------------------------------------------------------------------------- effects

/// After every message: the screen is made when Connect is shown and dropped when it is
/// left; the fields show the form; the leave guard is held exactly while the draft is
/// dirty; the unsaved bar takes the focus when it appears; a part asked for is brought
/// into view.
pub fn refresh(model: &mut Model) {
    if model.ui.view != View::Connect {
        if model.connect.mounted {
            if model.connect.guarded {
                let _ = model.ui.set_leave_guard(false);
            }
            model.connect.remount();
            model.dirty = true;
        }
        return;
    }
    if !model.connect.mounted {
        model.connect.remount();
        model.connect.mounted = true;
        model.requests.extend([
            HostRequest::GetCaInfo,
            HostRequest::ListAndroidDevices,
            HostRequest::ListIosSimulators,
        ]);
        model.dirty = true;
    }
    sync_fields(model);
    let key = model.theme.key();
    if model.connect.theme.value() != Some(key) {
        let at = model
            .connect
            .theme
            .options
            .iter()
            .position(|o| o.value == key);
        model.connect.theme.selected = at;
    }

    let dirty = changes(model).dirty();
    if dirty != model.connect.guarded {
        model.connect.guarded = dirty;
        let _ = model.ui.set_leave_guard(dirty);
        model.dirty = true;
    }
    let pending = model.ui.pending_leave().is_some();
    if pending && !model.connect.bar_shown {
        model.connect.bar_shown = true;
        model.connect.theme.open = false;
        rest_on(model, stop_focus(ConnectStop::UnsavedSave));
    } else if !pending && model.connect.bar_shown {
        model.connect.bar_shown = false;
        if matches!(
            focused_stop(model),
            Some(ConnectStop::UnsavedSave | ConnectStop::UnsavedDiscard | ConnectStop::UnsavedStay)
        ) {
            rest_on(model, crate::views::tab_order::home(View::Connect));
        }
    }

    let request = model.ui.connect_focus;
    let loaded = form(model).is_some();
    if model.connect.focused != Some((request.seq, loaded)) {
        model.connect.focused = Some((request.seq, loaded));
        match request.part {
            None => {
                if !matches!(model.focus, Focus::Screen(_)) {
                    rest_on(model, crate::views::tab_order::home(View::Connect));
                }
            }
            Some(part) => bring_into_view(model, part, loaded),
        }
    }
}

/// The focus put somewhere without scrolling to it (where the app's focus rests on the
/// screen itself).
fn rest_on(model: &mut Model, focus: Focus) {
    model.focus = focus;
    model.connect.revealed = Some(focus);
    model.dirty = true;
}

/// The rows the page has on screen at the terminal's size.
fn viewport(model: &Model) -> u16 {
    let bar = if model.ui.pending_leave().is_some() {
        BAR_ROWS
    } else {
        0
    };
    model.size.1.saturating_sub(2 + bar)
}

/// `bring_into_view`: the part's top a row below the top of the screen, its heading
/// (or the skip list's field) focused. Settings and Skip exist once the settings are
/// loaded.
fn bring_into_view(model: &mut Model, part: ConnectPart, loaded: bool) {
    if part == ConnectPart::Skip && !loaded {
        return;
    }
    let page = page_of(model, &Theme::dark());
    let Some(top) = page.head_y(part) else {
        return;
    };
    let max = page.y().saturating_sub(viewport(model));
    model.connect.scroll = top.saturating_sub(1).min(max);
    rest_on(model, anchor_focus(part));
    model.connect.anchor = Some(part);
}

/// What has the focus while a part is brought into view.
fn anchor_focus(part: ConnectPart) -> Focus {
    if part == ConnectPart::Skip {
        stop_focus(ConnectStop::SkipField)
    } else {
        heading(part)
    }
}

/// The fields are controlled, as in React: each shows the form's value.
fn sync_fields(model: &mut Model) {
    let form = form(model);
    let mcp_port = form.as_ref().map_or_else(
        || {
            model
                .app
                .mcp
                .as_ref()
                .map_or(DEFAULT_MCP_PORT, |mcp| mcp.port)
                .into()
        },
        |form| form.mcp_port,
    );
    let c = &mut model.connect;
    set_if_changed(&mut c.mcp_port, shown(mcp_port));
    let Some(form) = form else { return };
    set_if_changed(&mut c.port, shown(form.port));
    set_if_changed(&mut c.max_flows, shown(form.max_flows));
    set_if_changed(&mut c.endpoint, form.endpoint);
    // The same text leaves the cursor where it is (`Editor::set_text`).
    c.skip.set_text(&form.skip);
}

fn set_if_changed(field: &mut crate::widgets::field::Field, value: String) {
    if field.text() != value {
        field.set_text(value);
    }
}

fn edit(model: &mut Model, patch: impl FnOnce(&mut SettingsForm)) {
    model.connect.draft_error = None;
    model.connect.draft = form(model).map(|mut form| {
        patch(&mut form);
        form
    });
    sync_fields(model);
    model.dirty = true;
}

fn discard(model: &mut Model) {
    model.connect.draft = None;
    model.connect.draft_error = None;
    sync_fields(model);
    model.dirty = true;
}

// ---------------------------------------------------------------------------- the save

/// ⌘S saves the settings from anywhere on the screen.
pub fn save_action(model: &mut Model) {
    if model.ui.dialog.is_some() || model.ui.command_open {
        return;
    }
    if changes(model).dirty() && model.connect.saving.is_none() {
        save(model, false);
    }
}

/// The app's `save`: the update preferences (their own file), then the engine settings
/// (which may restart the proxy), then the agents' port, each after the one before
/// answered. `then_settle`: what waits behind the leave guard goes on if all is saved.
fn save(model: &mut Model, then_settle: bool) {
    let (Some(draft), Some(settings)) = (model.connect.draft.clone(), model.app.settings.clone())
    else {
        if then_settle {
            model.dirty |= model.ui.settle_leave(true);
        }
        return;
    };
    let run = SaveRun {
        step: SaveStep::Update,
        changed: changes(model),
        mcp: model.app.mcp.clone(),
        draft,
        settings,
        then_settle,
    };
    model.connect.draft_error = None;
    model.dirty = true;
    advance(model, run, None);
}

/// Sends the next step after `after`, or finishes when none is left.
fn advance(model: &mut Model, mut run: SaveRun, after: Option<SaveStep>) {
    let steps = [SaveStep::Update, SaveStep::Engine, SaveStep::Mcp];
    let from = after.map_or(0, |after| {
        steps.iter().position(|s| *s == after).unwrap_or(0) + 1
    });
    for step in &steps[from..] {
        let request = match step {
            SaveStep::Update if run.changed.update => HostRequest::SaveUpdatePrefs(UpdatePrefs {
                endpoint: run.draft.endpoint.trim().to_string(),
                auto_check: run.draft.auto_check,
            }),
            SaveStep::Engine if run.changed.engine => {
                HostRequest::SaveSettings(engine_of(&run.draft, &run.settings))
            }
            // An endpoint that failed to start is tried again, as the old settings did.
            SaveStep::Mcp
                if run.changed.mcp || run.mcp.as_ref().is_some_and(|m| m.error.is_some()) =>
            {
                HostRequest::SaveMcpPrefs(McpPrefs {
                    enabled: run.mcp.as_ref().is_some_and(|mcp| mcp.enabled),
                    port: agents_port(run.draft.mcp_port),
                })
            }
            _ => continue,
        };
        run.step = *step;
        model.requests.push(request);
        model.connect.saving = Some(run);
        return;
    }
    finish(model, run, Ok(()));
}

/// The error, and whether the draft is done with even so.
fn finish(model: &mut Model, run: SaveRun, result: Result<(), (String, bool)>) {
    let c = &mut model.connect;
    c.saving = None;
    let ok = match result {
        Ok(()) => {
            c.draft = None;
            true
        }
        Err((error, done)) => {
            if done {
                c.draft = None;
            }
            c.draft_error = Some(error);
            false
        }
    };
    sync_fields(model);
    if run.then_settle {
        let _ = model.ui.settle_leave(ok);
    }
    model.dirty = true;
}

/// The step waiting for this kind of answer, taken.
fn take_run(model: &mut Model, step: SaveStep) -> Option<SaveRun> {
    if model.connect.saving.as_ref().map(|run| run.step) == Some(step) {
        model.connect.saving.take()
    } else {
        None
    }
}

// ---------------------------------------------------------------------------- answers

/// A host answer for the screen. Called by `Model::apply_host` before the model takes
/// the answer itself (the status, the settings, the update preferences).
pub fn answered(model: &mut Model, result: &HostResult) {
    if !model.connect.mounted {
        return;
    }
    let now_dirty = match result {
        HostResult::CaInfo(info) => {
            let c = &mut model.connect;
            if c.trusting {
                c.trusting = false;
                match info {
                    Ok(ca) => {
                        c.ca = Some(ca.clone());
                        model.toast("Certificate installed and trusted");
                    }
                    Err(error) => c.mac_error = Some(error.clone()),
                }
            } else {
                match info {
                    Ok(ca) => c.ca = Some(ca.clone()),
                    Err(error) => c.ca_error = Some(error.clone()),
                }
            }
            true
        }
        HostResult::CaRevealed(Err(error)) => {
            model.connect.mac_error = Some(error.clone());
            true
        }
        HostResult::SystemProxy(switched) => {
            model.connect.switching = false;
            if let Err(error) = switched {
                model.connect.mac_error = Some(error.clone());
            }
            true
        }
        HostResult::AndroidDevices(list) => {
            model.connect.set_android(Listed::answered(list.clone()));
            true
        }
        HostResult::AndroidProxySet { serial, result } => {
            let c = &mut model.connect;
            match result {
                Ok(list) => {
                    c.set_android(Listed::answered(Ok(list.clone())));
                    c.android_rows.insert(serial.clone(), RowState::default());
                }
                Err(error) => {
                    c.android_rows.insert(
                        serial.clone(),
                        RowState {
                            busy: false,
                            error: Some(error.clone()),
                        },
                    );
                }
            }
            true
        }
        HostResult::AndroidCaInstalled { serial, result } => {
            let c = &mut model.connect;
            match result {
                Ok(path) => {
                    c.done.pushed.insert(serial.clone(), path.clone());
                    c.android_rows.insert(serial.clone(), RowState::default());
                }
                Err(error) => {
                    c.android_rows.insert(
                        serial.clone(),
                        RowState {
                            busy: false,
                            error: Some(error.clone()),
                        },
                    );
                }
            }
            true
        }
        HostResult::IosSimulators(list) => {
            model.connect.ios = Listed::answered(list.clone());
            true
        }
        HostResult::IosCaInstalled(installed) => {
            let Some(udid) = model.connect.ios_busy.take() else {
                return;
            };
            match installed {
                Ok(()) => {
                    let name = model
                        .connect
                        .ios
                        .list
                        .iter()
                        .flatten()
                        .find(|sim| sim.udid == udid)
                        .map_or_else(|| udid.clone(), |sim| sim.name.clone());
                    model.connect.done.installed.insert(udid);
                    model.toast(format!("Certificate installed on {name}"));
                }
                Err(error) => model.connect.ios_error = Some(error.clone()),
            }
            true
        }
        HostResult::UpdatePrefsSaved(saved) => {
            let Some(run) = take_run(model, SaveStep::Update) else {
                return;
            };
            match saved {
                Ok(_) => advance(model, run, Some(SaveStep::Update)),
                Err(error) => finish(model, run, Err((error.clone(), false))),
            }
            true
        }
        HostResult::SettingsSaved { result, .. } => {
            let Some(run) = take_run(model, SaveStep::Engine) else {
                return;
            };
            // The model reports the failure in a toast and keeps the settings it had.
            match result {
                Ok(_) => advance(model, run, Some(SaveStep::Engine)),
                Err(_) => finish(
                    model,
                    run,
                    Err(("The engine settings were not saved.".to_string(), false)),
                ),
            }
            true
        }
        HostResult::McpPrefsSaved(saved) => {
            if let Some(run) = take_run(model, SaveStep::Mcp) {
                let result = match saved {
                    Err(error) => Err((error.clone(), false)),
                    // Saved, but agents cannot connect: stay, so that is seen.
                    Ok(status) => match &status.error {
                        Some(error) => Err((format!("AI agents: {error}"), true)),
                        None => Ok(()),
                    },
                };
                finish(model, run, result);
            } else if model.connect.agents_busy {
                model.connect.agents_busy = false;
                if let Err(error) = saved {
                    model.connect.agents_error = Some(error.clone());
                }
            }
            true
        }
        HostResult::UpdateCheck {
            endpoint, result, ..
        } => {
            let c = &mut model.connect;
            // Edited while the check ran: the answer is about an address no longer in
            // the field, and editing put the check back to idle.
            if !matches!(&c.check, CheckState::Checking(asked) if asked == endpoint) {
                return;
            }
            c.check = match result {
                Ok(check) => CheckState::Done(check.clone()),
                Err(error) => CheckState::Failed(error.clone()),
            };
            true
        }
        HostResult::CliInstalled(installed) => {
            model.connect.installing_cli = false;
            match installed {
                Ok(path) => model.toast(format!("Installed {path}")),
                Err(error) => model.connect.cli_error = Some(error.clone()),
            }
            true
        }
        _ => false,
    };
    model.dirty |= now_dirty;
}

// ---------------------------------------------------------------------------- acting

fn copy(model: &mut Model, text: &str, done: &str) {
    // The tests do not touch the machine's clipboard.
    let copied = if cfg!(test) {
        Ok(())
    } else {
        crate::widgets::clipboard::copy(text)
    };
    match copied {
        Ok(()) => model.toast(done.to_string()),
        Err(_) => model.toast("Could not copy to the clipboard"),
    }
}

fn mcp_url(model: &Model) -> String {
    let port = model.app.mcp.as_ref().map_or(DEFAULT_MCP_PORT, |m| m.port);
    model.app.mcp.as_ref().map_or_else(
        || format!("http://127.0.0.1:{port}/mcp"),
        |mcp| mcp.url.clone(),
    )
}

fn apply_agents(model: &mut Model, enabled: bool) {
    let port = model.app.mcp.as_ref().map_or(DEFAULT_MCP_PORT, |m| m.port);
    model.connect.agents_busy = true;
    model.connect.agents_error = None;
    model
        .requests
        .push(HostRequest::SaveMcpPrefs(McpPrefs { enabled, port }));
    model.dirty = true;
}

fn refresh_android(model: &mut Model) {
    model.connect.android.busy = true;
    model.requests.push(HostRequest::ListAndroidDevices);
    model.dirty = true;
}

fn refresh_ios(model: &mut Model) {
    model.connect.ios.busy = true;
    model.requests.push(HostRequest::ListIosSimulators);
    model.dirty = true;
}

/// The skip list typed: the draft takes the text as it is, one host per line; saving
/// trims it (`skip_lines`).
fn skip_edited(model: &mut Model) {
    let text = model.connect.skip.text();
    edit(model, |form| form.skip = text);
}

/// Keys in the skip list's text area: Tab goes on, Esc leaves it for its heading (once
/// its find box is closed), the rest is the editor's, and what it leaves (Ctrl+S, Ctrl+K
/// …) the window's.
fn skip_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    let editor = &mut model.connect.skip;
    editor.focused = true;
    match key.code {
        KeyCode::Tab | KeyCode::BackTab => return false,
        KeyCode::Esc if !editor.find_open() => {
            rest_on(model, heading(ConnectPart::Skip));
            return true;
        }
        _ => {}
    }
    if !editor.wants(key) {
        return false;
    }
    if editor.handle(event) == Some(WidgetEvent::Changed) {
        skip_edited(model);
    }
    model.dirty = true;
    true
}

/// A control pressed, by Enter, Space or a click.
fn press(model: &mut Model, stop: ConnectStop) {
    let c = &mut model.connect;
    let busy_row = |c: &crate::model::connect::ConnectState, serial: &str| {
        c.android_rows.get(serial).is_some_and(|row| row.busy)
    };
    match stop {
        ConnectStop::UnsavedSave => {
            if c.saving.is_none() {
                save(model, true);
            }
        }
        // The bar goes: the focus rests on the page where it is, as the app's falls back
        // to the screen's own.
        ConnectStop::UnsavedDiscard => {
            discard(model);
            rest_on(model, crate::views::tab_order::home(View::Connect));
            model.dirty |= model.ui.settle_leave(true);
        }
        ConnectStop::UnsavedStay => {
            rest_on(model, crate::views::tab_order::home(View::Connect));
            model.dirty |= model.ui.settle_leave(false);
        }
        ConnectStop::Trust => {
            if !c.trusting {
                c.trusting = true;
                c.mac_error = None;
                model.requests.push(HostRequest::InstallCaOnMac);
            }
        }
        ConnectStop::ShowFile => {
            if c.ca.is_some() {
                model.requests.push(HostRequest::RevealCa);
            }
        }
        ConnectStop::SystemProxy => {
            if !c.switching {
                let on = model
                    .app
                    .status
                    .as_ref()
                    .is_some_and(|status| status.system_proxy_enabled);
                c.switching = true;
                c.mac_error = None;
                model.requests.push(HostRequest::SetSystemProxy(!on));
            }
        }
        ConnectStop::InstallCli => {
            if !c.installing_cli {
                c.installing_cli = true;
                c.cli_error = None;
                model.requests.push(HostRequest::InstallCli);
            }
        }
        ConnectStop::AndroidRefresh => {
            if !c.android.busy {
                refresh_android(model);
            }
        }
        ConnectStop::AndroidProxy(i) | ConnectStop::AndroidPush(i) => {
            let Some(device) = c.android.list.as_ref().and_then(|l| l.get(i)).cloned() else {
                return;
            };
            if device.state != "device" || busy_row(c, &device.serial) {
                return;
            }
            c.android_rows.insert(
                device.serial.clone(),
                RowState {
                    busy: true,
                    error: None,
                },
            );
            model.requests.push(match stop {
                ConnectStop::AndroidProxy(_) => {
                    HostRequest::SetAndroidProxy(device.serial, device.proxy.is_empty())
                }
                _ => HostRequest::InstallCaOnAndroid(device.serial),
            });
        }
        ConnectStop::AndroidSnippet => copy(
            model,
            NETWORK_SECURITY_CONFIG,
            "Snippet copied: add it to your debug build",
        ),
        ConnectStop::IosRefresh => {
            if !c.ios.busy {
                refresh_ios(model);
            }
        }
        ConnectStop::IosInstall(i) => {
            let Some(sim) = c.ios.list.as_ref().and_then(|l| l.get(i)).cloned() else {
                return;
            };
            if c.ios_busy.is_none() {
                c.ios_busy = Some(sim.udid.clone());
                c.ios_error = None;
                model
                    .requests
                    .push(HostRequest::InstallCaOnIosSimulator(sim.udid));
            }
        }
        ConnectStop::Agents => {
            // The switch applies at once, as `delegate on` does; the port waits for Save.
            if let Some(mcp) = &model.app.mcp {
                if !c.agents_busy {
                    let on = !mcp.enabled;
                    apply_agents(model, on);
                }
            }
        }
        ConnectStop::AgentsRetry => {
            if !c.agents_busy {
                apply_agents(model, true);
            }
        }
        ConnectStop::CopyUrl => {
            let url = mcp_url(model);
            copy(model, &url, "Address copied");
        }
        ConnectStop::CopyCommand => {
            let command = claude_code_command(&mcp_url(model));
            copy(model, &command, "Command copied: run it in a terminal");
        }
        ConnectStop::Discard => {
            if c.saving.is_none() {
                discard(model);
            }
        }
        ConnectStop::Save => {
            if c.saving.is_none() && changes(model).dirty() {
                save(model, false);
            }
        }
        ConnectStop::AllowLan => edit(model, |f| f.allow_lan = !f.allow_lan),
        ConnectStop::IgnoreCertErrors => edit(model, |f| {
            f.ignore_upstream_cert_errors = !f.ignore_upstream_cert_errors
        }),
        ConnectStop::TraceLines => edit(model, |f| f.accept_trace_lines = !f.accept_trace_lines),
        ConnectStop::AutoCheck => edit(model, |f| f.auto_check = !f.auto_check),
        ConnectStop::CheckNow => check_now(model),
        ConnectStop::ShowDetails => model.dirty |= model.ui.open_dialog(Some(Dialog::Update)),
        ConnectStop::Port
        | ConnectStop::MaxFlows
        | ConnectStop::AgentsPort
        | ConnectStop::Endpoint
        | ConnectStop::SkipField
        | ConnectStop::Theme => {}
    }
    model.dirty = true;
}

/// Checks the address as typed, saved or not, as the old settings did. The answer comes
/// back as an automatic check would, so the model takes it without a toast and the
/// screen shows it.
fn check_now(model: &mut Model) {
    let endpoint = form(model)
        .map(|form| form.endpoint.trim().to_string())
        .unwrap_or_default();
    if endpoint.is_empty() || matches!(model.connect.check, CheckState::Checking(_)) {
        return;
    }
    model.connect.check = CheckState::Checking(endpoint.clone());
    model.requests.push(HostRequest::UpdateCheck {
        endpoint,
        automatic: true,
    });
}

/// A field's text changed: the form takes it.
fn field_changed(model: &mut Model, stop: ConnectStop) {
    let Some(text) = model.connect.field(stop).map(|f| f.text().to_string()) else {
        return;
    };
    match stop {
        ConnectStop::Port => edit(model, |f| f.port = digits(&text)),
        ConnectStop::MaxFlows => edit(model, |f| f.max_flows = digits(&text)),
        ConnectStop::AgentsPort => edit(model, |f| f.mcp_port = digits(&text)),
        ConnectStop::Endpoint => {
            edit(model, |f| f.endpoint = text);
            // The answer shown belongs to the address that was checked.
            model.connect.check = CheckState::Idle;
        }
        _ => {}
    }
}

fn choose_theme(model: &mut Model, at: usize) {
    let value = model.connect.theme.options.get(at).map(|o| o.value.clone());
    if let Some(choice) = parse_theme_choice(value.as_deref()) {
        model.set_theme(choice);
    }
}

// ---------------------------------------------------------------------------- input

fn scroll_by(model: &mut Model, rows: i32) {
    let c = &mut model.connect;
    c.anchor = None;
    let max = c.content.saturating_sub(c.viewport) as i32;
    let next = (c.scroll as i32 + rows).clamp(0, max.max(0)) as u16;
    if next != c.scroll {
        c.scroll = next;
        model.dirty = true;
    }
}

/// Keys while the focus is on the screen. True when the screen took the key.
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) -> bool {
    if actions::is(Action::Quit, key) {
        return false;
    }
    // The theme list owns the keys while open.
    if model.connect.theme.open {
        if let Some(WidgetEvent::Selected(at)) = model.connect.theme.handle(event) {
            choose_theme(model, at);
        }
        model.dirty = true;
        return true;
    }
    if actions::is(Action::Save, key) {
        save_action(model);
        return true;
    }
    let stop = focused_stop(model);
    if stop == Some(ConnectStop::SkipField) {
        return skip_key(model, key, event);
    }
    if let Some(stop) = stop.filter(|s| s.is_field()) {
        return field_key(model, stop, key, event);
    }
    if stop == Some(ConnectStop::Theme) {
        let select = &mut model.connect.theme;
        select.focused = true;
        if select.handle(event) == Some(WidgetEvent::Pressed) {
            model.dirty = true;
            return true;
        }
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let half = (model.connect.viewport / 2).max(1) as i32;
    match key.code {
        KeyCode::Enter | KeyCode::Char(' ') if plain => match stop {
            Some(stop) => {
                press(model, stop);
                true
            }
            None => false,
        },
        KeyCode::Down | KeyCode::Char('j') if plain => {
            scroll_by(model, 1);
            true
        }
        KeyCode::Up | KeyCode::Char('k') if plain => {
            scroll_by(model, -1);
            true
        }
        KeyCode::PageDown => {
            scroll_by(model, half);
            true
        }
        KeyCode::Char('d') if ctrl => {
            scroll_by(model, half);
            true
        }
        KeyCode::PageUp => {
            scroll_by(model, -half);
            true
        }
        KeyCode::Char('u') if ctrl => {
            scroll_by(model, -half);
            true
        }
        KeyCode::Home | KeyCode::Char('g') if plain => {
            scroll_by(model, i32::MIN / 2);
            true
        }
        KeyCode::End | KeyCode::Char('G') if !ctrl => {
            scroll_by(model, i32::MAX / 2);
            true
        }
        _ => false,
    }
}

/// Keys in a field: Esc leaves it for its part's heading, the window's keys with Ctrl or
/// Alt go on, the rest is the field's.
fn field_key(model: &mut Model, stop: ConnectStop, key: &KeyEvent, event: &Event) -> bool {
    match key.code {
        KeyCode::Tab | KeyCode::BackTab => return false,
        KeyCode::Esc => {
            let part = stop.part().unwrap_or(ConnectPart::Settings);
            rest_on(model, heading(part));
            return true;
        }
        KeyCode::Enter => return true,
        _ => {}
    }
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && actions::lookup(model, key).is_some()
    {
        return false;
    }
    let Some(field) = model.connect.field_mut(stop) else {
        return false;
    };
    field.focused = true;
    if field.handle(event) == Some(WidgetEvent::Changed) {
        field_changed(model, stop);
    }
    model.dirty = true;
    true
}

/// A bracketed paste: into the field that has the focus.
pub fn handle_paste(model: &mut Model, text: &str) {
    let Some(stop) = focused_stop(model).filter(|s| s.is_field()) else {
        return;
    };
    if stop == ConnectStop::SkipField {
        let editor = &mut model.connect.skip;
        editor.focused = true;
        if editor.handle(&Event::Paste(text.to_string())) == Some(WidgetEvent::Changed) {
            skip_edited(model);
        }
        model.dirty = true;
        return;
    }
    let Some(field) = model.connect.field_mut(stop) else {
        return;
    };
    field.focused = true;
    if field.handle(&Event::Paste(text.to_string())) == Some(WidgetEvent::Changed) {
        field_changed(model, stop);
    }
    model.dirty = true;
}

/// The mouse over the screen: the wheel scrolls the page, a click presses a control or
/// puts the keyboard in a field. True when it was the screen's.
pub fn handle_mouse(model: &mut Model, mouse: &MouseEvent, event: &Event) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    if model.connect.theme.open {
        if click(event).is_some() {
            if let Some(WidgetEvent::Selected(i)) = model.connect.theme.handle(event) {
                choose_theme(model, i);
            }
            model.dirty = true;
            return true;
        }
        return matches!(
            mouse.kind,
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
        );
    }
    let inside = model.connect.area.contains(at);
    // The skip list takes its own wheel, clicks and drags.
    if model.frame.hit.at(at) == Some(Target::Connect(ConnectStop::SkipField))
        || (matches!(mouse.kind, MouseEventKind::Drag(_)) && has(model, ConnectStop::SkipField))
    {
        if click(event).is_some() {
            rest_on(model, stop_focus(ConnectStop::SkipField));
        }
        let focused = has(model, ConnectStop::SkipField);
        let editor = &mut model.connect.skip;
        editor.focused = focused;
        if editor.handle(event) == Some(WidgetEvent::Changed) {
            skip_edited(model);
        }
        model.dirty = true;
        return true;
    }
    match mouse.kind {
        MouseEventKind::ScrollDown if inside => {
            scroll_by(model, 3);
            true
        }
        MouseEventKind::ScrollUp if inside => {
            scroll_by(model, -3);
            true
        }
        _ if click(event).is_some() => match model.frame.hit.at(at) {
            Some(Target::Connect(stop)) => {
                if stop.is_field() {
                    rest_on(model, stop_focus(stop));
                    if let Some(field) = model.connect.field_mut(stop) {
                        field.focused = true;
                        let _ = field.handle(event);
                    }
                } else if stop == ConnectStop::Theme {
                    rest_on(model, stop_focus(stop));
                    model.connect.theme.focused = true;
                    let _ = model.connect.theme.handle(event);
                } else {
                    // A click leaves the focus where it was, as WebKit does with a button.
                    press(model, stop);
                }
                true
            }
            _ => inside,
        },
        _ => false,
    }
}

// ---------------------------------------------------------------------------- drawing

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    f.render_widget(Frame_::new().style(theme.page()), area);
    model.connect.area = Rect::default();
    if area.width < 20 || area.height < 4 {
        return;
    }
    let bar = model.ui.pending_leave().is_some() && area.height > BAR_ROWS + 2;
    let bar_rows = if bar { BAR_ROWS } else { 0 };
    let view = Rect::new(
        area.x + 1,
        area.y + bar_rows,
        area.width - 2,
        area.height - bar_rows,
    );
    if bar {
        unsaved_bar(
            f,
            Rect::new(view.x, area.y, view.width, BAR_ROWS),
            model,
            theme,
        );
    }
    let page = cards::build(model, theme, view.width);
    let c = &mut model.connect;
    c.area = view;
    c.viewport = view.height;
    c.content = page.y();

    // A part brought into view stays at the top while the cards above it grow.
    if let Some(part) = c.anchor {
        match page.head_y(part) {
            Some(top) if model.focus == anchor_focus(part) => c.scroll = top.saturating_sub(1),
            _ => c.anchor = None,
        }
    }
    // The focus moved to a control or a heading: scroll just enough to show it.
    if c.revealed != Some(model.focus) {
        let place = match model.focus {
            Focus::Screen(ScreenPart::ConnectStop(stop)) => page.place(stop),
            Focus::Screen(ScreenPart::Connect(part)) => page.head_y(part).map(|y| (y, 1)),
            _ => None,
        };
        if let Some((y, h)) = place {
            // The last row first, then the first: a tall control shows its top.
            let bottom = nearest(c.scroll as usize, c.viewport as usize, (y + h - 1) as usize);
            c.scroll = nearest(bottom, c.viewport as usize, y as usize) as u16;
        }
        c.revealed = Some(model.focus);
    }
    let max = c.content.saturating_sub(c.viewport);
    c.scroll = c.scroll.min(max);
    let scroll = c.scroll;

    for (i, row) in page
        .rows
        .iter()
        .skip(scroll as usize)
        .take(view.height as usize)
        .enumerate()
    {
        let rect = Rect::new(view.x, view.y + i as u16, view.width, 1);
        f.render_widget(Paragraph::new(Line::from(row.clone())), rect);
    }

    for item in &page.items {
        if item.y < scroll || item.y + item.h > scroll + view.height {
            continue;
        }
        let rect = Rect::new(
            view.x + item.x,
            view.y + item.y - scroll,
            item.w.min(view.width.saturating_sub(item.x)),
            item.h,
        );
        if rect.width == 0 {
            continue;
        }
        let focused = model.focus == stop_focus(item.stop);
        match item.kind {
            Kind::Hit => {}
            Kind::Field => {
                if let Some(field) = model.connect.field_mut(item.stop) {
                    field.focused = focused;
                    // The labelled fields put their label above the input.
                    field.label = match item.stop {
                        ConnectStop::Port => "Proxy port".into(),
                        ConnectStop::MaxFlows => "Keep at most".into(),
                        ConnectStop::Endpoint => "Update server".into(),
                        _ => String::new(),
                    };
                    field.draw(f, rect, theme);
                }
            }
            Kind::Editor => {
                let editor = &mut model.connect.skip;
                editor.focused = focused;
                editor.draw(f, rect, theme);
            }
            Kind::Select => {
                let select = &mut model.connect.theme;
                select.focused = focused;
                select.draw(f, rect, theme);
            }
        }
        model.frame.hit.push(rect, Target::Connect(item.stop));
    }
    if model.connect.theme.open {
        model.connect.theme.draw_popup(f, f.area(), theme);
    }
}

/// `UnsavedBar`: one bar, when something is waiting for the unsaved settings.
fn unsaved_bar(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    let block = Frame_::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme.warn))
        .style(theme.panel_style());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let buttons = [
        (ConnectStop::UnsavedSave, "Save", ButtonVariant::Raised),
        (ConnectStop::UnsavedDiscard, "Discard", ButtonVariant::Ghost),
        (ConnectStop::UnsavedStay, "Stay", ButtonVariant::Ghost),
    ]
    .map(|(stop, label, variant)| {
        (
            stop,
            button(label).variant(variant).focused(has(model, stop)),
        )
    });
    let right: u16 = buttons.iter().map(|(_, b)| b.width() + 1).sum();
    let text = "This screen has unsaved edits.";
    let room = inner.width.saturating_sub(right + 1);
    let mut spans = vec![Span::raw(" "), page::clipped(text, room, theme.text())];
    let used: u16 = spans.iter().map(|s| s.width() as u16).sum();
    let mut x = inner.width.saturating_sub(right).max(used + 1);
    spans.push(Span::raw(" ".repeat((x - used) as usize)));
    for (stop, b) in &buttons {
        let w = b.width();
        model.frame.hit.push(
            Rect::new(
                inner.x + x,
                inner.y,
                w.min(inner.width.saturating_sub(x)),
                1,
            ),
            Target::Connect(*stop),
        );
        spans.extend(b.line(theme, w).spans);
        spans.push(Span::raw(" "));
        x += w + 1;
    }
    f.render_widget(Paragraph::new(Line::from(spans)), inner);
}
