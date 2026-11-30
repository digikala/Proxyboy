//! Connect driven the way the terminal drives it: `Msg::Term` events into the model, the
//! host's answers as `Msg::Host`, the frame drawn into a `TestBackend` (ARCHITECTURE.md
//! D10).

use super::*;
use crate::msg::Msg;
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render, theme};
use proxyboy_core::Settings;
use proxyboy_host::mcp::McpStatus;
use proxyboy_host::system::{adb::AndroidDevice, simctl::IosSimulator};
use proxyboy_host::CaInfo;

fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    render(w, h, |f| crate::views::frame::draw(f, model, &t))
}

fn send(model: &mut Model, event: Event) {
    model.update(Msg::Term(event));
}

fn key(model: &mut Model, code: KeyCode) {
    send(model, press(code));
}

fn ctrl(model: &mut Model, c: char) {
    send(model, press_with(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn typed(model: &mut Model, text: &str) {
    for c in text.chars() {
        key(model, KeyCode::Char(c));
    }
}

fn answer(model: &mut Model, result: HostResult) {
    model.update(Msg::Host(result));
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

fn ca(trusted: bool) -> CaInfo {
    CaInfo {
        cert_path: "/data/proxyboy-ca.pem".into(),
        fingerprint: "3F:9A:11:C2:7B:04:DE:55:90:1A:6C:EE:42:B8:0D:73".into(),
        not_after: "2036-11-30".into(),
        common_name: "Proxyboy CA".into(),
        trusted_on_mac: trusted,
    }
}

fn pixel(proxy: &str) -> AndroidDevice {
    AndroidDevice {
        serial: "emulator-5554".into(),
        model: "Pixel 8".into(),
        state: "device".into(),
        is_emulator: true,
        proxy: proxy.into(),
    }
}

fn iphone() -> IosSimulator {
    IosSimulator {
        udid: "A1B2".into(),
        name: "iPhone 16".into(),
        runtime: "iOS 18.1".into(),
    }
}

fn requests(model: &mut Model) -> Vec<HostRequest> {
    model.take_requests()
}

/// Connect open at `width` x `height` with the settings loaded and the host's answers
/// in, drawn once so the mouse has its map.
fn connect(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    model.app.settings = Some(Settings {
        ssl_exclude: vec!["pinned.bank.test".into()],
        ..Settings::default()
    });
    model.app.mcp = Some(mcp(9191));
    model.update.prefs = Some(UpdatePrefs {
        endpoint: "https://updates.test/latest".into(),
        auto_check: true,
    });
    model.update.current_version = "0.1.0".into();
    let _ = model.ui.open_connect(None);
    model.update(Msg::Tick);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [
            HostRequest::GetCaInfo,
            HostRequest::ListAndroidDevices,
            HostRequest::ListIosSimulators
        ]
    ));
    answer(&mut model, HostResult::CaInfo(Ok(ca(true))));
    answer(&mut model, HostResult::AndroidDevices(Ok(vec![pixel("")])));
    answer(&mut model, HostResult::IosSimulators(Ok(vec![iphone()])));
    let _ = shot(&mut model);
    model
}

/// The whole page as text, the rows the screen does not show included.
fn page_text(model: &Model) -> String {
    page_of(model, &Theme::dark())
        .rows
        .iter()
        .map(|row| row.iter().map(|s| s.content.as_ref()).collect::<String>() + "\n")
        .collect()
}

fn focus_on(model: &mut Model, stop: ConnectStop) {
    model.focus = stop_focus(stop);
    model.dirty = true;
}

#[test]
fn connect_at_80x24() {
    let mut model = connect(80, 24);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn connect_at_120x40() {
    let mut model = connect(120, 40);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn connect_at_200x60() {
    let mut model = connect(200, 60);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn settings_scrolled_into_view_at_120x40() {
    let mut model = connect(120, 40);
    ctrl(&mut model, ',');
    assert_eq!(model.focus, heading(ConnectPart::Settings));
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn the_status_bar_says_what_is_set_up() {
    let mut model = connect(200, 60);
    assert_eq!(
        status(&model),
        "certificate trusted · system proxy off · 0 devices set up"
    );
    let out = shot(&mut model);
    assert!(out.contains("certificate trusted · system proxy off"));
    assert!(out.contains("Ctrl+, settings"));
}

#[test]
fn a_setting_typed_makes_a_draft_that_ctrl_s_saves() {
    let mut model = connect(120, 40);
    focus_on(&mut model, ConnectStop::Port);
    assert!(crate::views::tab_order::typing(&model));
    // Letters are dropped, as `digits` drops them; the field shows the number.
    key(&mut model, KeyCode::Backspace);
    typed(&mut model, "1x");
    assert_eq!(model.connect.port.text(), "9091");
    assert_eq!(model.connect.draft.as_ref().map(|d| d.port), Some(9091));
    assert!(model.ui.has_leave_guard());
    let out = shot(&mut model);
    assert!(out.contains("unsaved"));
    assert!(page_text(&model).contains("Saving restarts the proxy"));

    ctrl(&mut model, 's');
    let asked = requests(&mut model);
    let [HostRequest::SaveSettings(next)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(next.port, 9091);
    assert_eq!(next.ssl_exclude, ["pinned.bank.test"]);
    assert!(shot(&mut model).contains("Saving…"));
    // A second Ctrl+S while saving does nothing.
    ctrl(&mut model, 's');
    assert!(requests(&mut model).is_empty());

    let saved = next.clone();
    answer(
        &mut model,
        HostResult::SettingsSaved {
            settings: saved,
            result: Ok(test::status(2)),
        },
    );
    assert!(model.connect.draft.is_none() && model.connect.saving.is_none());
    assert!(!model.ui.has_leave_guard());
    assert_eq!(model.app.settings.as_ref().map(|s| s.port), Some(9091));
    assert!(!shot(&mut model).contains("unsaved"));
}

#[test]
fn a_save_goes_through_the_update_engine_and_agents_files_in_turn() {
    let mut model = connect(120, 40);
    focus_on(&mut model, ConnectStop::AutoCheck);
    key(&mut model, KeyCode::Char(' '));
    focus_on(&mut model, ConnectStop::AgentsPort);
    key(&mut model, KeyCode::Backspace);
    typed(&mut model, "2");
    focus_on(&mut model, ConnectStop::TraceLines);
    key(&mut model, KeyCode::Enter);
    let out = shot(&mut model);
    assert!(out.contains("Moves to port 9192 when you save the settings."));

    focus_on(&mut model, ConnectStop::Save);
    key(&mut model, KeyCode::Enter);
    let asked = requests(&mut model);
    assert!(
        matches!(asked.as_slice(), [HostRequest::SaveUpdatePrefs(p)] if !p.auto_check),
        "{asked:?}"
    );
    answer(
        &mut model,
        HostResult::UpdatePrefsSaved(Ok(UpdatePrefs {
            endpoint: "https://updates.test/latest".into(),
            auto_check: false,
        })),
    );
    let asked = requests(&mut model);
    let [HostRequest::SaveSettings(next)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert!(!next.accept_trace_lines == Settings::default().accept_trace_lines);
    let next = next.clone();
    answer(
        &mut model,
        HostResult::SettingsSaved {
            settings: next,
            result: Ok(test::status(2)),
        },
    );
    let asked = requests(&mut model);
    assert!(
        matches!(asked.as_slice(), [HostRequest::SaveMcpPrefs(p)] if p.port == 9192 && !p.enabled),
        "{asked:?}"
    );
    // Saved, but the agents cannot connect: the draft is done with and the error shows.
    answer(
        &mut model,
        HostResult::McpPrefsSaved(Ok(McpStatus {
            error: Some("Port 9192 is already in use".into()),
            ..mcp(9192)
        })),
    );
    assert!(model.connect.draft.is_none());
    assert_eq!(
        model.connect.draft_error.as_deref(),
        Some("AI agents: Port 9192 is already in use")
    );
    assert!(shot(&mut model).contains("AI agents: Port 9192 is already in use"));
}

#[test]
fn a_failed_engine_save_keeps_the_draft_and_says_so() {
    let mut model = connect(120, 40);
    focus_on(&mut model, ConnectStop::AllowLan);
    key(&mut model, KeyCode::Enter);
    ctrl(&mut model, 's');
    let asked = requests(&mut model);
    let [HostRequest::SaveSettings(next)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    let next = next.clone();
    answer(
        &mut model,
        HostResult::SettingsSaved {
            settings: next,
            result: Err("Port 9090 is already in use".into()),
        },
    );
    assert!(model.connect.draft.is_some());
    assert_eq!(
        model.connect.draft_error.as_deref(),
        Some("The engine settings were not saved.")
    );
    // Discard drops the draft and the guard.
    focus_on(&mut model, ConnectStop::Discard);
    key(&mut model, KeyCode::Enter);
    assert!(model.connect.draft.is_none() && model.connect.draft_error.is_none());
    assert!(!model.ui.has_leave_guard());
}

#[test]
fn skip_asks_for_the_text_area_which_is_one_host_per_line() {
    let mut model = connect(120, 40);
    // The `skip` command and the live rules' "N hosts skipped" open Connect at Skip.
    let _ = model.ui.open_connect(Some(ConnectPart::Skip));
    model.update(Msg::Tick);
    assert_eq!(model.focus, stop_focus(ConnectStop::SkipField));
    let out = shot(&mut model);
    assert!(out.contains("SKIP: HOSTS LEFT ENCRYPTED"));
    assert!(out.contains("pinned.bank.test"));
    assert_eq!(model.connect.skip.text(), "pinned.bank.test");

    // Typed at the end: Enter is a new line, as in the app's text area.
    send(&mut model, press_with(KeyCode::End, KeyModifiers::CONTROL));
    key(&mut model, KeyCode::Enter);
    typed(&mut model, "*.apple.com");
    assert_eq!(
        model.connect.draft.as_ref().unwrap().skip,
        "pinned.bank.test\n*.apple.com"
    );
    assert!(model.ui.has_leave_guard());
    assert!(shot(&mut model).contains("*.apple.com"));
    // Ctrl+S from inside the text area saves the trimmed lines.
    ctrl(&mut model, 's');
    let asked = requests(&mut model);
    assert!(
        matches!(asked.as_slice(), [HostRequest::SaveSettings(s)]
            if s.ssl_exclude == ["pinned.bank.test", "*.apple.com"]),
        "{asked:?}"
    );

    // Esc leaves the text area for its heading, then Tab comes back into it.
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, heading(ConnectPart::Skip));
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, stop_focus(ConnectStop::SkipField));
    // A paste goes in at the cursor.
    send(&mut model, Event::Paste("x.test\n".into()));
    assert!(model
        .connect
        .draft
        .as_ref()
        .unwrap()
        .skip
        .contains("x.test"));
    // A click elsewhere on the page and one back on the text area.
    let _ = shot(&mut model);
    let at = model
        .frame
        .hit
        .rect(Target::Connect(ConnectStop::SkipField))
        .unwrap();
    model.focus = heading(ConnectPart::Skip);
    send(&mut model, click_at(at.x + 2, at.y + 1));
    assert_eq!(model.focus, stop_focus(ConnectStop::SkipField));
}

#[test]
fn tab_walks_the_cards_then_the_settings() {
    let mut model = connect(200, 60);
    let all = stops(&model);
    let at = |stop| all.iter().position(|s| *s == stop_focus(stop)).unwrap();
    // Card by card, as the page is read, whatever the columns.
    assert!(at(ConnectStop::ShowFile) < at(ConnectStop::SystemProxy));
    assert!(at(ConnectStop::InstallCli) < at(ConnectStop::AndroidRefresh));
    assert!(at(ConnectStop::AndroidSnippet) < at(ConnectStop::IosRefresh));
    assert!(at(ConnectStop::IosInstall(0)) < at(ConnectStop::Agents));
    assert!(at(ConnectStop::CopyCommand) < at(ConnectStop::Port));
    assert!(at(ConnectStop::TraceLines) < at(ConnectStop::SkipField));
    assert!(at(ConnectStop::SkipField) < at(ConnectStop::Endpoint));
    assert_eq!(all.last(), Some(&stop_focus(ConnectStop::Theme)));
    // A heading the screen focused is where Tab goes on from.
    model.focus = heading(ConnectPart::Ios);
    let all = stops(&model);
    let h = all
        .iter()
        .position(|s| *s == heading(ConnectPart::Ios))
        .unwrap();
    assert_eq!(all[h + 1], stop_focus(ConnectStop::IosRefresh));
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, stop_focus(ConnectStop::IosRefresh));
}

#[test]
fn the_cards_act_on_the_host_and_take_its_answers() {
    let mut model = connect(120, 40);
    // Android: set the proxy, then push the certificate.
    focus_on(&mut model, ConnectStop::AndroidProxy(0));
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::SetAndroidProxy(serial, true)] if serial == "emulator-5554"
    ));
    answer(
        &mut model,
        HostResult::AndroidProxySet {
            serial: "emulator-5554".into(),
            result: Ok(vec![pixel("192.168.1.20:9090")]),
        },
    );
    // Focused, "Proxy set" offers the undo.
    assert!(shot(&mut model).contains("Clear proxy"));
    assert_eq!(
        status(&model),
        "certificate trusted · system proxy off · 1 device set up"
    );
    focus_on(&mut model, ConnectStop::AndroidPush(0));
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::InstallCaOnAndroid(serial)] if serial == "emulator-5554"
    ));
    answer(
        &mut model,
        HostResult::AndroidCaInstalled {
            serial: "emulator-5554".into(),
            result: Ok("/sdcard/Download/proxyboy-ca.crt".into()),
        },
    );
    let out = shot(&mut model);
    assert!(out.contains("Certificate pushed"));
    assert!(out.contains("Proxy set"));

    // iOS: install on the simulator.
    focus_on(&mut model, ConnectStop::IosInstall(0));
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::InstallCaOnIosSimulator(udid)] if udid == "A1B2"
    ));
    answer(&mut model, HostResult::IosCaInstalled(Ok(())));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Certificate installed on iPhone 16")
    );

    // The agents' switch applies at once; copy says so.
    focus_on(&mut model, ConnectStop::Agents);
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::SaveMcpPrefs(p)] if p.enabled && p.port == 9191
    ));
    answer(
        &mut model,
        HostResult::McpPrefsSaved(Ok(McpStatus {
            enabled: true,
            running: true,
            ..mcp(9191)
        })),
    );
    assert!(!model.connect.agents_busy);
    focus_on(&mut model, ConnectStop::CopyCommand);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Command copied: run it in a terminal")
    );

    // What was done stays across visits.
    key(&mut model, KeyCode::Esc);
    let _ = model.ui.open_connect(None);
    model.update(Msg::Tick);
    assert!(model.connect.done.installed.contains("A1B2"));
    assert!(model.connect.done.pushed.contains_key("emulator-5554"));
}

#[test]
fn trusting_the_certificate_and_install_cli() {
    let mut model = connect(120, 40);
    answer(&mut model, HostResult::CaInfo(Ok(ca(false))));
    let out = shot(&mut model);
    assert!(out.contains("Root certificate is not"));
    assert!(out.contains("Trust it"));
    focus_on(&mut model, ConnectStop::Trust);
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::InstallCaOnMac]
    ));
    assert!(shot(&mut model).contains("Trusting…"));
    answer(&mut model, HostResult::CaInfo(Ok(ca(true))));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Certificate installed and trusted")
    );

    focus_on(&mut model, ConnectStop::InstallCli);
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::InstallCli]
    ));
    answer(
        &mut model,
        HostResult::CliInstalled(Err("Permission denied (os error 13)".into())),
    );
    assert!(shot(&mut model).contains("Could not install: Permission denied (os error 13)"));
    key(&mut model, KeyCode::Enter);
    let _ = requests(&mut model);
    answer(
        &mut model,
        HostResult::CliInstalled(Ok("/usr/local/bin/proxyboy".into())),
    );
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Installed /usr/local/bin/proxyboy")
    );
    assert!(model.connect.cli_error.is_none());
}

#[test]
fn check_now_asks_the_address_as_typed_and_shows_the_answer() {
    let mut model = connect(200, 60);
    focus_on(&mut model, ConnectStop::CheckNow);
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        requests(&mut model).as_slice(),
        [HostRequest::UpdateCheck { endpoint, automatic: true }] if endpoint == "https://updates.test/latest"
    ));
    answer(
        &mut model,
        HostResult::UpdateCheck {
            endpoint: "https://updates.test/latest".into(),
            automatic: true,
            result: Ok(proxyboy_host::update::UpdateCheck {
                current_version: "0.1.0".into(),
                latest_version: Some("0.2.0".into()),
                update_available: true,
                published_at: None,
                changelog: vec![],
                arch: "arm64".into(),
                download: None,
            }),
        },
    );
    // No toast, no dialog: the screen says it.
    assert!(model.ui.toast.is_none() && model.ui.dialog.is_none());
    assert!(shot(&mut model).contains("Version 0.2.0 is available. Show details…"));
    focus_on(&mut model, ConnectStop::ShowDetails);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.dialog, Some(Dialog::Update));
}

#[test]
fn the_theme_picker_lists_the_themes_and_sets_one() {
    let mut model = connect(120, 40);
    focus_on(&mut model, ConnectStop::Theme);
    key(&mut model, KeyCode::Enter);
    assert!(model.connect.theme.open);
    assert!(crate::views::tab_order::typing(&model));
    let out = shot(&mut model);
    assert!(out.contains("High contrast"));
    // Esc closes the list, one step.
    key(&mut model, KeyCode::Esc);
    assert!(!model.connect.theme.open);
    assert_eq!(model.ui.view, View::Connect);
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Home);
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.theme,
        proxyboy_logic::theme::ThemeChoice::Theme(proxyboy_logic::theme::ThemeId::Light)
    );
}

#[test]
fn a_paste_goes_into_the_focused_field() {
    let mut model = connect(120, 40);
    focus_on(&mut model, ConnectStop::Endpoint);
    model.connect.endpoint.set_text("");
    send(
        &mut model,
        Event::Paste("https://example.test/latest".into()),
    );
    assert_eq!(
        model.connect.draft.as_ref().unwrap().endpoint,
        "https://example.test/latest"
    );
    // Ctrl+K still opens the command bar from a field.
    ctrl(&mut model, 'k');
    assert!(model.ui.command_open);
}

#[test]
fn a_part_asked_for_stays_at_the_top_while_the_cards_above_it_grow() {
    let mut model = connect(80, 24);
    answer(&mut model, HostResult::AndroidDevices(Ok(vec![])));
    let _ = model.ui.open_connect(Some(ConnectPart::Agents));
    model.update(Msg::Tick);
    let _ = shot(&mut model);
    let top = |model: &Model| page_of(model, &Theme::dark()).head_y(ConnectPart::Agents);
    assert_eq!(Some(model.connect.scroll + 1), top(&model));
    // The device list arrives later and makes the Android card taller.
    answer(
        &mut model,
        HostResult::AndroidDevices(Ok(vec![pixel(""), pixel("")])),
    );
    let _ = shot(&mut model);
    assert_eq!(Some(model.connect.scroll + 1), top(&model));
    assert!(shot(&mut model)
        .lines()
        .nth(2)
        .unwrap()
        .contains("AI agents"));
    // Once the page is scrolled by hand it stays where it was put.
    key(&mut model, KeyCode::Char('j'));
    assert!(model.connect.anchor.is_none());
}

#[test]
fn ctrl_s_saves_the_settings_from_the_top_bar_too() {
    let mut model = connect(120, 40);
    focus_on(&mut model, ConnectStop::AllowLan);
    key(&mut model, KeyCode::Enter);
    assert!(changes(&model).dirty());
    let _ = requests(&mut model);
    // The focus in a bar is not on the screen, but Ctrl+S is the view's.
    model.focus = Focus::TopBar(crate::model::TopStop::Command);
    ctrl(&mut model, 's');
    let asked = requests(&mut model);
    assert!(
        matches!(asked.as_slice(), [HostRequest::SaveSettings(s)] if !s.allow_lan),
        "{asked:?}"
    );
}

#[test]
fn a_focused_setting_shows_its_tooltip_in_the_status_bar() {
    let mut model = connect(200, 60);
    focus_on(&mut model, ConnectStop::IgnoreCertErrors);
    let tip = "For staging servers with self-signed certificates. Leave it off otherwise.";
    assert_eq!(hint(&model).as_deref(), Some(tip));
    assert!(shot(&mut model).contains(tip));
    focus_on(&mut model, ConnectStop::TraceLines);
    assert!(hint(&model)
        .unwrap()
        .contains("http://127.0.0.1:9090/trace, or through the proxy"));
    focus_on(&mut model, ConnectStop::Port);
    assert_eq!(hint(&model), None);
}
