//! What Connect shows, top to bottom: the heading of `mod.rs` (ConnectScreen.tsx), the
//! four cards of `cards.rs` (This Mac, Android, iOS, AI agents) and the settings of
//! `settings.rs` (the heading row with unsaved, the error, Discard and Save; then
//! Engine, Skip: hosts left encrypted, Updates and look). The copy is the app's.
//!
//! What differs from the app, and why:
//! - The skip list's text area is `widgets::editor`, four lines tall, without the app's
//!   drag grip (a terminal row is the unit; the editor scrolls instead).
//! - "Proxy set" says "Clear proxy" while it has the focus: the app shows it while the
//!   pointer is on it, and a terminal has no hover.
//! - The `install cli` button of PLAN.md decision 1 is on This Mac; the app has none.
//! - Tooltips have no hover to show on; the checkboxes' titles, the limit's and the
//!   Android proxy button's show in the status bar while they have the focus
//!   (`super::hint`).

use proxyboy_host::system::adb::AndroidDevice;
use proxyboy_logic::platform::{IS_WINDOWS, OS, THIS_MACHINE, THIS_MACHINE_TITLE};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use super::page::{beside, bold, card, clipped, columns, inner_height, Block, Kind, Row};
use super::{address, changes, form, has, heading_focused, CERTIFICATE_PAGE};
use crate::model::app::claude_code_command;
use crate::model::connect::{CheckState, ConnectStop as S, DEFAULT_MCP_PORT};
use crate::model::ui::ConnectPart;
use crate::model::Model;
use crate::theme::Theme;
use crate::views::focused;
use crate::widgets::button::{button, Button, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::checkbox::checkbox;
use crate::widgets::switch::{switch, TRACK};
use crate::widgets::width;

/// The narrowest a card or a settings group gets before the grid has fewer columns.
pub const MIN_CARD: u16 = 40;
/// `gap-4` between cards.
pub const GAP: u16 = 2;

fn btn(model: &Model, stop: S, label: &str, variant: ButtonVariant, disabled: bool) -> Button {
    button(label)
        .variant(variant)
        .disabled(disabled)
        .focused(has(model, stop))
}

fn ghost(model: &Model, stop: S, label: &str, disabled: bool) -> Button {
    btn(model, stop, label, ButtonVariant::Ghost, disabled)
}

fn spans(button: &Button, theme: &Theme) -> Vec<Span<'static>> {
    button.line(theme, button.width()).spans
}

/// Runs wrapped in what is left of the row after `actions`, which sit at the right of
/// its first line; when that leaves too little, the actions get a row of their own.
fn with_actions(
    block: &mut Block,
    indent: u16,
    runs: &[(String, Style)],
    actions: &[(S, Button)],
    theme: &Theme,
) {
    let buttons: u16 = actions.iter().map(|(_, b)| b.width() + 1).sum();
    let room = block.width.saturating_sub(indent + buttons);
    let action_row = |row: Row| {
        actions.iter().fold(row, |row, (stop, button)| {
            row.stop(*stop, spans(button, theme))
                .text(" ", Style::new())
        })
    };
    if room < 12 {
        block.runs(indent, runs);
        block.row(action_row(Row::new().to(indent)));
        return;
    }
    let lines = super::page::wrap_runs(runs, room.saturating_sub(1) as usize);
    let mut lines = lines.into_iter();
    let first = lines.next().unwrap_or_default();
    let at = block.width.saturating_sub(buttons);
    block.row(action_row(Row::new().to(indent).spans(first).to(at)));
    for line in lines {
        block.row(Row::new().to(indent).spans(line));
    }
}

/// The header of a card: the title (the heading the screen focuses when asked for the
/// card), the aside in faint, the action at the right.
fn title_row(
    model: &Model,
    theme: &Theme,
    block: &mut Block,
    part: ConnectPart,
    title: &str,
    aside: Option<&str>,
    action: Option<(S, Button)>,
) {
    let right = aside.map_or(0, |a| width(a) as u16 + 1)
        + action.as_ref().map_or(0, |(_, b)| b.width() + 1);
    let mut style = bold(theme.text());
    if heading_focused(model, part) {
        style = focused(style, theme);
    }
    let room = block.width.saturating_sub(right);
    let mut row = Row::new()
        .spans(vec![clipped(title, room.saturating_sub(1), style)])
        .to(block.width.saturating_sub(right));
    if let Some(aside) = aside {
        row = row.text(aside, theme.dim_text()).text(" ", Style::new());
    }
    if let Some((stop, button)) = action {
        row = row.stop(stop, spans(&button, theme));
    }
    block.head(part);
    block.row(row);
    block.blank();
}

fn err(block: &mut Block, indent: u16, text: &str, theme: &Theme) {
    block.para(indent, text, theme.err_text());
}

// ---------------------------------------------------------------- This Mac

fn mac_card(model: &Model, theme: &Theme, iw: u16) -> (Block, Block) {
    let c = &model.connect;
    let mut b = Block::new(iw);
    title_row(
        model,
        theme,
        &mut b,
        ConnectPart::Mac,
        THIS_MACHINE_TITLE,
        None,
        None,
    );
    let system_proxy = model
        .app
        .status
        .as_ref()
        .is_some_and(|status| status.system_proxy_enabled);
    let ca = c.ca.as_ref();
    let dot = match ca {
        None => theme.faint,
        Some(ca) if ca.trusted_on_mac => theme.signal_dot,
        Some(_) => theme.warn,
    };
    let state = match ca {
        None if c.ca_error.is_some() => "Could not read the root certificate",
        None => "Checking the root certificate…",
        Some(ca) if ca.trusted_on_mac => "Root certificate is trusted",
        Some(_) => "Root certificate is not trusted yet",
    };
    let untrusted = ca.is_some_and(|ca| !ca.trusted_on_mac);
    let mut actions = Vec::new();
    if untrusted {
        let label = if c.trusting {
            "Trusting…"
        } else {
            "Trust it"
        };
        actions.push((
            S::Trust,
            btn(model, S::Trust, label, ButtonVariant::Raised, c.trusting),
        ));
    }
    actions.push((
        S::ShowFile,
        ghost(model, S::ShowFile, "Show file", ca.is_none()),
    ));
    with_actions(
        &mut b,
        0,
        &[
            ("● ".to_string(), Style::new().fg(dot)),
            (state.to_string(), theme.text()),
        ],
        &actions,
        theme,
    );
    if let Some(ca) = ca {
        b.para(
            2,
            format!("{} · valid until {}", ca.common_name, ca.not_after),
            theme.dim_text(),
        );
        b.para(
            2,
            format!("SHA-256\u{a0}{}", ca.fingerprint),
            theme.dim_text(),
        );
    }
    if untrusted {
        b.para(
            2,
            if IS_WINDOWS {
                "Windows asks you to confirm before it adds a root certificate."
            } else {
                "macOS asks for your password to change trust settings."
            },
            theme.dim_text(),
        );
    }
    if let Some(error) = &c.ca_error {
        err(&mut b, 0, error, theme);
    }
    b.blank();
    let toggle = switch(system_proxy, format!("Use Proxyboy as the {OS} proxy"))
        .disabled(c.switching)
        .focused(has(model, S::SystemProxy));
    let label = format!("{OS} sends HTTP and HTTPS through Proxyboy");
    let lines = super::page::wrap_runs(
        &[(label, theme.text())],
        iw.saturating_sub(TRACK + 1) as usize,
    );
    for (i, line) in lines.into_iter().enumerate() {
        let row = if i == 0 {
            Row::new()
                .stop(S::SystemProxy, toggle.track(theme))
                .text(" ", Style::new())
        } else {
            Row::new().to(TRACK + 1)
        };
        b.row(row.spans(line));
    }
    b.para(
        TRACK + 1,
        "The proxy settings it had come back when you switch this off or quit.",
        theme.dim_text(),
    );
    if let Some(error) = &c.mac_error {
        err(&mut b, 0, error, theme);
    }
    b.blank();
    // PLAN.md decision 1.
    let label = if c.installing_cli {
        "Installing…"
    } else {
        "Install the proxyboy command"
    };
    b.row(Row::new().stop(
        S::InstallCli,
        spans(&ghost(model, S::InstallCli, label, c.installing_cli), theme),
    ));
    b.para(
        0,
        format!(
            "Links {} to this program, so proxyboy runs in any terminal.",
            crate::host::CLI_LINK
        ),
        theme.dim_text(),
    );
    if let Some(error) = &c.cli_error {
        err(&mut b, 0, &format!("Could not install: {error}"), theme);
    }

    let mut note = Block::new(iw);
    note.para(
        0,
        format!(
            "The certificate and its key are made on first launch and never leave {THIS_MACHINE}."
        ),
        theme.muted_text(),
    );
    (b, note)
}

// ---------------------------------------------------------------- Android

fn android_row(model: &Model, theme: &Theme, b: &mut Block, i: usize, device: &AndroidDevice) {
    let c = &model.connect;
    let row = c
        .android_rows
        .get(&device.serial)
        .cloned()
        .unwrap_or_default();
    let pushed = c.done.pushed.get(&device.serial);
    let ready = device.state == "device";
    let has_proxy = !device.proxy.is_empty();
    let mut name = Vec::new();
    if !device.model.is_empty() && device.model != device.serial {
        name.push((device.model.clone(), theme.text()));
        name.push((format!(" · {}", device.serial), theme.muted_text()));
    } else {
        name.push((device.serial.clone(), theme.text()));
    }
    b.runs(0, &name);
    if !ready {
        b.para(
            0,
            format!(
                "Not ready: {}. Unlock the device and allow USB debugging, then refresh.",
                device.state
            ),
            theme.warn_text(),
        );
    } else {
        let proxy = if has_proxy {
            // Done, so it wears the signal outline; with the focus it offers the undo.
            let label = if has(model, S::AndroidProxy(i)) {
                "Clear proxy"
            } else {
                "Proxy set"
            };
            btn(
                model,
                S::AndroidProxy(i),
                label,
                ButtonVariant::Signal,
                row.busy,
            )
        } else {
            ghost(model, S::AndroidProxy(i), "Set proxy", row.busy)
        };
        let push = if pushed.is_some() {
            btn(
                model,
                S::AndroidPush(i),
                "Certificate pushed",
                ButtonVariant::Signal,
                row.busy,
            )
        } else {
            ghost(model, S::AndroidPush(i), "Push certificate", row.busy)
        };
        if proxy.width() + 1 + push.width() <= b.width {
            b.row(
                Row::new()
                    .stop(S::AndroidProxy(i), spans(&proxy, theme))
                    .text(" ", Style::new())
                    .stop(S::AndroidPush(i), spans(&push, theme)),
            );
        } else {
            b.row(Row::new().stop(S::AndroidProxy(i), spans(&proxy, theme)));
            b.row(Row::new().stop(S::AndroidPush(i), spans(&push, theme)));
        }
        if let Some(pushed) = pushed {
            b.runs(
                0,
                &[
                    ("Copied to ".into(), theme.dim_text()),
                    (pushed.clone(), theme.text()),
                    (
                        ". On the device, choose Install a certificate → CA certificate and pick it."
                            .into(),
                        theme.dim_text(),
                    ),
                ],
            );
        }
    }
    if let Some(error) = &row.error {
        err(b, 0, error, theme);
    }
}

fn android_card(model: &Model, theme: &Theme, iw: u16) -> (Block, Block) {
    let c = &model.connect;
    let (address, port) = {
        let (ip, port) = address(model);
        (format!("{ip}:{port}"), port)
    };
    let mut b = Block::new(iw);
    let refresh = ghost(model, S::AndroidRefresh, "Refresh", c.android.busy);
    title_row(
        model,
        theme,
        &mut b,
        ConnectPart::Android,
        "Android",
        Some("over adb"),
        Some((S::AndroidRefresh, refresh)),
    );
    if let Some(error) = &c.android.error {
        err(&mut b, 0, error, theme);
    } else {
        match &c.android.list {
            None => b.para(0, "Looking for devices…", theme.dim_text()),
            Some(list) if list.is_empty() => b.para(
                0,
                "No device found. Start an emulator or connect a device with USB debugging on.",
                theme.dim_text(),
            ),
            Some(list) => {
                for (i, device) in list.iter().enumerate() {
                    if i > 0 {
                        b.blank();
                    }
                    android_row(model, theme, &mut b, i, device);
                }
            }
        }
    }
    b.blank();
    b.runs(
        0,
        &[
            ("By hand: Wi-Fi proxy ".into(), theme.dim_text()),
            (address.clone(), theme.text()),
            (" on a device, or ".into(), theme.dim_text()),
            ("10.0.2.2".into(), theme.text()),
            (" port ".into(), theme.dim_text()),
            (port.to_string(), theme.text()),
            (" on an emulator.".into(), theme.dim_text()),
        ],
    );

    let mut note = Block::new(iw);
    note.para(
        0,
        "Apps trust it only if they opt in, usually in debug builds.",
        theme.muted_text(),
    );
    let mut link = theme.text().add_modifier(Modifier::UNDERLINED);
    if has(model, S::AndroidSnippet) {
        link = focused(link, theme);
    }
    note.row(Row::new().stop(
        S::AndroidSnippet,
        vec![clipped(
            "Copy the network_security_config snippet",
            iw,
            link,
        )],
    ));
    (b, note)
}

// ---------------------------------------------------------------- iOS

fn ios_card(model: &Model, theme: &Theme, iw: u16) -> (Block, Block) {
    let c = &model.connect;
    let (ip, port) = address(model);
    let mut b = Block::new(iw);
    let refresh = ghost(model, S::IosRefresh, "Refresh", c.ios.busy);
    title_row(
        model,
        theme,
        &mut b,
        ConnectPart::Ios,
        "iOS",
        Some("simulators"),
        Some((S::IosRefresh, refresh)),
    );
    let common_name =
        c.ca.as_ref()
            .map_or("the Proxyboy CA".to_string(), |ca| ca.common_name.clone());
    if let Some(error) = &c.ios.error {
        err(&mut b, 0, error, theme);
    } else if IS_WINDOWS {
        b.para(
            0,
            "iOS simulators run only on a Mac. A real iPhone or iPad connects the same way from here.",
            theme.dim_text(),
        );
    } else {
        match &c.ios.list {
            None => b.para(0, "Looking for booted simulators…", theme.dim_text()),
            Some(list) if list.is_empty() => b.para(
                0,
                "No booted simulator. Start one from Xcode and refresh.",
                theme.dim_text(),
            ),
            Some(list) => {
                for (i, sim) in list.iter().enumerate() {
                    let installed = c.done.installed.contains(&sim.udid);
                    let busy = c.ios_busy.as_deref() == Some(sim.udid.as_str());
                    let install = if installed {
                        btn(
                            model,
                            S::IosInstall(i),
                            "Certificate installed",
                            ButtonVariant::Signal,
                            busy,
                        )
                    } else {
                        ghost(model, S::IosInstall(i), "Install certificate", busy)
                    };
                    with_actions(
                        &mut b,
                        0,
                        &[
                            (format!("{} ", sim.name), theme.text()),
                            (format!("· {}", sim.runtime), theme.muted_text()),
                        ],
                        &[(S::IosInstall(i), install)],
                        theme,
                    );
                }
                b.para(
                    0,
                    "Simulators use this Mac's network: switch on the system proxy under This Mac.",
                    theme.dim_text(),
                );
            }
        }
    }
    if let Some(error) = &c.ios_error {
        err(&mut b, 0, error, theme);
    }

    let mut note = Block::new(iw);
    note.para(0, "A real iPhone or iPad:", theme.muted_text());
    let muted = theme.muted_text();
    let fg = theme.text();
    let steps: [Vec<(String, Style)>; 5] = [
        vec![(
            format!("Join the same Wi-Fi network as {THIS_MACHINE}."),
            muted,
        )],
        vec![
            (
                "Settings → Wi-Fi → (i) → Configure Proxy → Manual: server ".into(),
                muted,
            ),
            (ip.clone(), fg),
            (", port ".into(), muted),
            (port.to_string(), fg),
            (".".into(), muted),
        ],
        vec![
            ("Open ".into(), muted),
            (CERTIFICATE_PAGE.into(), fg),
            (" in Safari and allow the profile download.".into(), muted),
        ],
        vec![(
            format!(
                "Settings → General → VPN & Device Management: install the {common_name} profile."
            ),
            muted,
        )],
        vec![(
            format!(
                "Settings → General → About → Certificate Trust Settings: switch on full trust for {common_name}."
            ),
            muted,
        )],
    ];
    for (i, step) in steps.iter().enumerate() {
        let lines = super::page::wrap_runs(step, iw.saturating_sub(3) as usize);
        for (j, line) in lines.into_iter().enumerate() {
            let row = if j == 0 {
                Row::new()
                    .text(format!("{}.", i + 1), theme.dim_text())
                    .to(3)
            } else {
                Row::new().to(3)
            };
            note.row(row.spans(line));
        }
    }
    (b, note)
}

// ---------------------------------------------------------------- AI agents

fn agents_card(model: &Model, theme: &Theme, iw: u16) -> (Block, Block) {
    let c = &model.connect;
    let mcp = model.app.mcp.as_ref();
    let port = mcp.map_or(DEFAULT_MCP_PORT, |mcp| mcp.port);
    let url = mcp.map_or_else(
        || format!("http://127.0.0.1:{port}/mcp"),
        |mcp| mcp.url.clone(),
    );
    let typed_port = form(model).map_or(u64::from(port), |form| form.mcp_port);
    let moved_to = if typed_port == 0 {
        u64::from(DEFAULT_MCP_PORT)
    } else {
        typed_port
    };
    let port_edited = moved_to != u64::from(port);
    let enabled = mcp.is_some_and(|mcp| mcp.enabled);
    let label = format!("Let AI agents on {THIS_MACHINE} connect");

    let mut b = Block::new(iw);
    title_row(
        model,
        theme,
        &mut b,
        ConnectPart::Agents,
        "AI agents",
        Some("delegate · MCP"),
        None,
    );
    let toggle = switch(enabled, label.clone())
        .disabled(c.agents_busy || mcp.is_none())
        .focused(has(model, S::Agents));
    let lines = super::page::wrap_runs(
        &[(label, theme.text())],
        iw.saturating_sub(TRACK + 1) as usize,
    );
    for (i, line) in lines.into_iter().enumerate() {
        let row = if i == 0 {
            Row::new()
                .stop(S::Agents, toggle.track(theme))
                .text(" ", Style::new())
        } else {
            Row::new().to(TRACK + 1)
        };
        b.row(row.spans(line));
    }
    // The port waits for Save with the other settings; the field is drawn over the row.
    let label_style = if has(model, S::AgentsPort) {
        focused(theme.muted_text(), theme)
    } else {
        theme.muted_text()
    };
    b.item(S::AgentsPort, 5, 8, 1, Kind::Field);
    b.row(Row::new().text("Port", label_style));
    if port_edited {
        b.para(
            0,
            format!("Moves to port {moved_to} when you save the settings."),
            theme.dim_text(),
        );
    }
    if let Some(error) = mcp
        .filter(|mcp| mcp.enabled)
        .and_then(|mcp| mcp.error.as_ref())
    {
        let retry = ghost(model, S::AgentsRetry, "Try again", c.agents_busy);
        with_actions(
            &mut b,
            0,
            &[(format!("Not running: {error}"), theme.err_text())],
            &[(S::AgentsRetry, retry)],
            theme,
        );
    }
    if let Some(error) = &c.agents_error {
        err(&mut b, 0, error, theme);
    }
    b.blank();
    with_actions(
        &mut b,
        0,
        &[(url.clone(), theme.text())],
        &[(S::CopyUrl, ghost(model, S::CopyUrl, "Copy", false))],
        theme,
    );
    with_actions(
        &mut b,
        0,
        &[(claude_code_command(&url), theme.muted_text())],
        &[(S::CopyCommand, ghost(model, S::CopyCommand, "Copy", false))],
        theme,
    );

    let mut note = Block::new(iw);
    note.para(
        0,
        "Agents can read captured traffic and manage rules. There is no password: while this is on, any program running as you can use it.",
        theme.muted_text(),
    );
    (b, note)
}

// ---------------------------------------------------------------- the settings

/// The heading row: Settings, unsaved, the error, Discard and Save.
fn settings_header(model: &Model, theme: &Theme, page: &mut Block) {
    let c = &model.connect;
    let dirty = changes(model).dirty();
    let saving = c.saving.is_some();
    let mut style = bold(theme.text());
    if heading_focused(model, ConnectPart::Settings) {
        style = focused(style, theme);
    }
    let mut row = Row::new().text("Settings", style);
    if dirty {
        row = row.text("  unsaved", theme.dim_text());
    }
    if dirty {
        let discard = ghost(model, S::Discard, "Discard", saving);
        let save = btn(
            model,
            S::Save,
            if saving { "Saving…" } else { "Save" },
            ButtonVariant::Raised,
            saving,
        )
        .hint("⌘S");
        let right = discard.width() + 1 + save.width();
        let at = page.width.saturating_sub(right).max(row.width() + 1);
        row = row
            .to(at)
            .stop(S::Discard, spans(&discard, theme))
            .text(" ", Style::new())
            .stop(S::Save, spans(&save, theme));
    }
    page.head(ConnectPart::Settings);
    page.row(row);
    if let Some(error) = &c.draft_error {
        page.para(0, error, theme.err_text());
    }
}

fn check_box(model: &Model, stop: S, checked: bool, label: &str, theme: &Theme, iw: u16) -> Row {
    let line = checkbox(checked, label)
        .focused(has(model, stop))
        .line(theme, iw);
    Row::new().stop(stop, line.spans)
}

fn legend(theme: &Theme, text: &str, focused_: bool) -> Vec<Span<'static>> {
    let span = caption(text, theme);
    if focused_ {
        vec![Span::styled(span.content, focused(span.style, theme))]
    } else {
        vec![span]
    }
}

fn engine_group(model: &Model, theme: &Theme, iw: u16) -> Block {
    let Some(form) = form(model) else {
        return Block::new(iw);
    };
    let mut b = Block::new(iw);
    b.row(Row::new().spans(legend(theme, "Engine", false)));
    b.blank();
    // "Proxy port" and "Keep at most", the unit after the number.
    let max_x = 12;
    let max_w = iw.saturating_sub(max_x + 7).clamp(6, 12);
    b.item(S::Port, 0, 10, 2, Kind::Field);
    b.item(S::MaxFlows, max_x, max_w, 2, Kind::Field);
    b.blank();
    b.row(Row::new().to(max_x + max_w).text(" flows", theme.text()));
    b.blank();
    b.row(check_box(
        model,
        S::AllowLan,
        form.allow_lan,
        "Allow phones and other devices on the network",
        theme,
        iw,
    ));
    b.row(check_box(
        model,
        S::IgnoreCertErrors,
        form.ignore_upstream_cert_errors,
        "Ignore certificate errors of servers",
        theme,
        iw,
    ));
    b.row(check_box(
        model,
        S::TraceLines,
        form.accept_trace_lines,
        "Accept trace lines from apps",
        theme,
        iw,
    ));
    if changes(model).restarts {
        b.blank();
        b.para(
            0,
            "Saving restarts the proxy: the port or network access changed.",
            theme.dim_text(),
        );
    }
    b
}

/// The lines the skip list's text area shows (`rows(4)`).
const SKIP_ROWS: u16 = 4;

fn skip_group(model: &Model, theme: &Theme, iw: u16) -> Block {
    let Some(form) = form(model) else {
        return Block::new(iw);
    };
    let mut b = Block::new(iw);
    b.head(ConnectPart::Skip);
    b.row(Row::new().spans(legend(
        theme,
        "Skip: hosts left encrypted",
        heading_focused(model, ConnectPart::Skip),
    )));
    b.blank();
    let _ = form;
    b.para(0, "One host per line, * allowed", theme.muted_text());
    // `rows(4)`: four lines inside the border.
    let rows = SKIP_ROWS + 2;
    b.item(S::SkipField, 0, iw, rows, Kind::Editor);
    for _ in 0..rows {
        b.blank();
    }
    b.para(
        0,
        "These pass through untouched, which keeps apps with certificate pinning working.",
        theme.muted_text(),
    );
    b
}

fn updates_group(model: &Model, theme: &Theme, iw: u16) -> Block {
    let c = &model.connect;
    let Some(form) = form(model) else {
        return Block::new(iw);
    };
    let mut b = Block::new(iw);
    b.row(Row::new().spans(legend(theme, "Updates and look", false)));
    b.blank();
    b.item(S::Endpoint, 0, iw, 2, Kind::Field);
    b.blank();
    b.blank();
    b.blank();
    let endpoint = form.endpoint.trim().to_string();
    let checking = matches!(c.check, CheckState::Checking(_));
    let check_now = btn(
        model,
        S::CheckNow,
        if checking { "Checking…" } else { "Check now" },
        ButtonVariant::Raised,
        endpoint.is_empty() || checking,
    );
    let auto = check_box(
        model,
        S::AutoCheck,
        form.auto_check,
        "Check automatically",
        theme,
        iw.saturating_sub(check_now.width() + 1),
    );
    let at = iw.saturating_sub(check_now.width());
    b.row(auto.to(at).stop(S::CheckNow, spans(&check_now, theme)));
    let version = Some(model.update.current_version.clone())
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| "…".to_string());
    b.runs(
        0,
        &[
            ("Installed: ".into(), theme.dim_text()),
            (format!("Proxyboy {version}"), theme.dim_text()),
        ],
    );
    check_result(model, theme, &mut b, !endpoint.is_empty());
    b.blank();
    let label = if has(model, S::Theme) {
        focused(theme.muted_text(), theme)
    } else {
        theme.muted_text()
    };
    b.row(Row::new().text("Theme", label));
    b.item(S::Theme, 0, iw.min(26), 1, Kind::Select);
    b.blank();
    b
}

fn check_result(model: &Model, theme: &Theme, b: &mut Block, configured: bool) {
    let c = &model.connect;
    if !configured {
        b.para(
            0,
            "No address: saving goes back to the built-in one.",
            theme.dim_text(),
        );
        return;
    }
    match &c.check {
        CheckState::Failed(error) => b.para(0, error, theme.err_text()),
        CheckState::Done(check) if check.update_available => {
            let text = format!(
                "Version {} is available. ",
                check.latest_version.clone().unwrap_or_default()
            );
            let mut link = Style::new().fg(theme.wire);
            if has(model, S::ShowDetails) {
                link = focused(link, theme);
            }
            let details = vec![Span::styled("Show details…", link)];
            if width(&text) as u16 + 13 <= b.width {
                b.row(
                    Row::new()
                        .text(text, theme.text())
                        .stop(S::ShowDetails, details),
                );
            } else {
                b.para(0, text, theme.text());
                b.row(Row::new().stop(S::ShowDetails, details));
            }
        }
        CheckState::Done(check) => b.para(
            0,
            if check.latest_version.is_none() {
                format!(
                    "Proxyboy {} is up to date: the server has no release yet.",
                    check.current_version
                )
            } else {
                format!("Proxyboy {} is up to date.", check.current_version)
            },
            Style::new().fg(theme.signal_fg),
        ),
        CheckState::Idle | CheckState::Checking(_) => {}
    }
}

// ---------------------------------------------------------------- the page

/// Cards in rows of `cols`, each row's cards as tall as its tallest.
fn grid(theme: &Theme, cards: Vec<(Block, Option<Block>)>, cols: u16, cw: u16) -> Block {
    let mut out = Block::new(cw * cols + GAP * (cols - 1));
    let mut cards = cards.into_iter().peekable();
    let mut first = true;
    while cards.peek().is_some() {
        let row: Vec<(Block, Option<Block>)> = cards.by_ref().take(cols as usize).collect();
        let inner = row
            .iter()
            .map(|(body, note)| inner_height(body, note.as_ref()))
            .max()
            .unwrap_or(0);
        let blocks = row
            .into_iter()
            .map(|(body, note)| card(theme, body, note, inner, cw))
            .collect();
        if !first {
            out.blank();
        }
        first = false;
        out.extend(beside(blocks, GAP), 0);
    }
    out
}

/// The whole page at `width` columns.
pub fn build(model: &Model, theme: &Theme, width_: u16) -> Block {
    let mut page = Block::new(width_);
    let (ip, port) = address(model);
    let sentence = format!("Point something at {ip}:{port} and let it trust the certificate.");
    if width(&sentence) as u16 + 9 <= width_ {
        page.row(
            Row::new()
                .text("Connect", bold(theme.text()))
                .text("  ", Style::new())
                .text(sentence, theme.muted_text()),
        );
    } else {
        page.row(Row::new().text("Connect", bold(theme.text())));
        page.para(0, sentence, theme.muted_text());
    }
    page.blank();

    let cols = columns(width_, 4, MIN_CARD, GAP);
    let cw = (width_ - GAP * (cols - 1)) / cols;
    let iw = cw.saturating_sub(4);
    let cards = [mac_card, android_card, ios_card, agents_card]
        .into_iter()
        .map(|make| {
            let (body, note) = make(model, theme, iw);
            (body, Some(note))
        })
        .collect();
    page.extend(grid(theme, cards, cols, cw), 0);
    page.blank();

    settings_header(model, theme, &mut page);
    page.blank();
    if form(model).is_none() {
        page.para(0, "Loading the settings…", theme.dim_text());
        return page;
    }
    let cols = columns(width_, 3, MIN_CARD, GAP);
    let cw = (width_ - GAP * (cols - 1)) / cols;
    let iw = cw.saturating_sub(4);
    let groups = [engine_group, skip_group, updates_group]
        .into_iter()
        .map(|make| (make(model, theme, iw), None))
        .collect();
    page.extend(grid(theme, groups, cols, cw), 0);
    page
}
