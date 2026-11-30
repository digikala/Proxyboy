//! Exposed ports driven as the terminal drives it: `Msg::Term` events into the model,
//! host answers back, the frame drawn into a `TestBackend` (ARCHITECTURE.md D10).

use super::*;
use crate::model::ui::{ToolTarget, View};
use crate::msg::{HostRequest, HostResult, Msg};
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render_qr, theme};
use crossterm::event::KeyCode;
use proxyboy_core::Rules;

const TOKEN: &str = "Zm9vYmFyYmF6cXV4cXV1eA";

fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    render_qr(w, h, |f| crate::views::frame::draw(f, model, &t))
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

fn listener(id: &str, port: u16, error: Option<&str>) -> ExposedListenerStatus {
    ExposedListenerStatus {
        rule_id: id.into(),
        local_port: port,
        error: error.map(String::from),
        warning: None,
    }
}

/// The mock's data (two ports: :4000 onto stage.example.com, :8888 for any host and
/// paired devices only), both listening, a phone paired; Exposed ports opened by Ctrl+4.
fn expose(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    if let Some(status) = model.app.status.as_mut() {
        status.engine.exposed_listeners = vec![
            listener("mock-expose-4000", 4000, None),
            listener("mock-expose-8888", 8888, None),
        ];
    }
    let devices: DeviceList = serde_json::from_value(serde_json::json!({
        "token": TOKEN,
        "devices": [{ "ip": "192.168.1.44", "name": "Pixel 8", "pairedAt": 1_700_000_000_000u64 }],
    }))
    .unwrap();
    model.update(Msg::Host(HostResult::Devices(devices)));
    ctrl(&mut model, '4');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Expose));
    let _ = shot(&mut model);
    model
}

fn editor(model: &Model) -> &E {
    match &model.rules.shown {
        Some(Shown::Expose(e)) => e,
        other => panic!("not Exposed ports: {other:?}"),
    }
}

fn draft(model: &Model) -> &ExposedPort {
    editor(model).draft.as_ref().expect("a draft")
}

fn saved(model: &Model) -> &[ExposedPort] {
    &model.app.rules.as_ref().unwrap().exposed_ports
}

fn focus(model: &mut Model, s: ExposeStop) {
    model.focus = stop(s);
    model.dirty = true;
    let _ = shot(model);
}

/// The tagged save sent, with its rules; the host has not answered yet.
fn sent(model: &mut Model) -> Option<(u64, Rules)> {
    model.take_requests().into_iter().find_map(|r| match r {
        HostRequest::SaveRulesTagged(rules, tag) => Some((tag, rules)),
        _ => None,
    })
}

/// The first port shown, with two domains picked by a header.
fn with_targets(model: &mut Model) {
    let rules = model.app.rules.as_mut().unwrap();
    rules.exposed_ports[0].targets = vec![
        ExposedTarget {
            name: "search".into(),
            host: "search.example.com".into(),
            port: 443,
        },
        ExposedTarget {
            name: "img".into(),
            host: "images.example.com".into(),
            port: 8443,
        },
    ];
    model.update(Msg::Tick);
    let _ = shot(model);
}

#[test]
fn a_port_open_with_targets() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = expose(w, h);
        with_targets(&mut model);
        assert_eq!(draft(&model).id, "mock-expose-4000");
        assert_eq!(
            the_port::reach(draft(&model), &editor(&model).expose),
            Reach::Several
        );
        // The form from its domains down, at the smaller sizes.
        if h < 60 {
            focus(&mut model, ExposeStop::TargetHost(1));
        }
        insta::assert_snapshot!(
            format!("a_port_open_with_targets_{w}x{h}"),
            shot(&mut model)
        );
    }
}

#[test]
fn the_pair_panel_with_a_qr_code() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = expose(w, h);
        commands_pair(&mut model, None);
        assert_eq!(draft(&model).id, "mock-expose-8888");
        assert_eq!(model.focus, stop(ExposeStop::Pair));
        // A GetStatus asks for the networks as the code is shown for the port.
        let out = shot(&mut model);
        assert!(out.contains("Scan to pair a device"), "{out}");
        assert!(out.contains('█'), "the code is drawn:\n{out}");
        insta::assert_snapshot!(format!("the_pair_panel_with_a_qr_code_{w}x{h}"), out);
    }
}

#[test]
fn a_port_in_trouble() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = expose(w, h);
        if let Some(status) = model.app.status.as_mut() {
            status.engine.exposed_listeners[0].error = Some("Port 4000 is already in use".into());
        }
        model.update(Msg::Tick);
        let out = shot(&mut model);
        assert!(out.contains("not open"), "{out}");
        insta::assert_snapshot!(format!("a_port_in_trouble_{w}x{h}"), out);
    }
}

/// `pair [port]` as the command runs it: Exposed ports with the pair panel asked for.
fn commands_pair(model: &mut Model, port: Option<u16>) {
    model.dirty |= model.ui.open_tool_view(
        RuleToolView::Expose,
        ToolTarget {
            pair: Some(PairRequest { port }),
            ..ToolTarget::default()
        },
    );
    model.update(Msg::Tick);
    let _ = shot(model);
}

#[test]
fn the_port_field_takes_digits_only_and_saves_with_ctrl_s() {
    let mut model = expose(120, 40);
    focus(&mut model, ExposeStop::LocalPort);
    assert!(crate::views::tab_order::typing(&model));
    for _ in 0..4 {
        key(&mut model, KeyCode::Backspace);
    }
    typed(&mut model, "8a0");
    assert_eq!(draft(&model).local_port, 80);
    assert_eq!(editor(&model).expose.local_port.text(), "80");
    typed(&mut model, "99999");
    assert_eq!(draft(&model).local_port, 65535);
    for _ in 0..5 {
        key(&mut model, KeyCode::Backspace);
    }
    typed(&mut model, "4100");
    assert_eq!(draft(&model).local_port, 4100);
    // Esc leaves the field for the list, one step.
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Expose));
    // Ctrl+S saves it, the host's answer settles it.
    let _ = model.take_requests();
    ctrl(&mut model, 's');
    let (tag, rules) = sent(&mut model).expect("a save");
    assert_eq!(rules.exposed_ports[0].local_port, 4100);
    let status = model.app.status.clone().unwrap();
    model.update(Msg::Host(HostResult::RulesSavedTagged(tag, Ok(status))));
    assert_eq!(saved(&model)[0].local_port, 4100);
    assert!(!editor(&model).dirty(saved(&model)));
}

#[test]
fn a_host_pasted_as_a_url_is_taken_apart_when_left() {
    let mut model = expose(120, 40);
    focus(&mut model, ExposeStop::RemoteHost);
    for _ in 0.."stage.example.com".len() {
        key(&mut model, KeyCode::Backspace);
    }
    send(&mut model, Event::Paste("https://api.test:8443/v1".into()));
    assert_eq!(draft(&model).remote_host, "https://api.test:8443/v1");
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, stop(ExposeStop::RemotePort));
    let rule = draft(&model);
    assert_eq!(
        (rule.remote_host.as_str(), rule.remote_port),
        ("api.test", 8443)
    );
    assert_eq!(editor(&model).expose.remote_port.text(), "8443");
}

#[test]
fn targets_are_added_and_removed_and_kept_aside() {
    let mut model = expose(120, 40);
    focus(&mut model, ExposeStop::Reach);
    // Several, picked by a header: one empty row on 443.
    key(&mut model, KeyCode::Right);
    assert_eq!(draft(&model).targets.len(), 1);
    assert_eq!(draft(&model).targets[0].port, 443);
    // Add domain by Enter.
    focus(&mut model, ExposeStop::AddDomain);
    key(&mut model, KeyCode::Enter);
    assert_eq!(draft(&model).targets.len(), 2);
    focus(&mut model, ExposeStop::TargetHost(1));
    typed(&mut model, "search.test");
    assert_eq!(draft(&model).targets[1].host, "search.test");
    // The name field's placeholder is the row's host.
    assert_eq!(
        editor(&model).expose.targets[1].name.placeholder,
        "search.test"
    );
    // One host puts the domains aside; Several brings them back.
    focus(&mut model, ExposeStop::Reach);
    key(&mut model, KeyCode::Left);
    assert!(draft(&model).targets.is_empty());
    assert!(!PANEL_STOPS(&model).contains(&ExposeStop::AddDomain));
    key(&mut model, KeyCode::Right);
    assert_eq!(draft(&model).targets[1].host, "search.test");
    // The remove button of a row by Enter; the keyboard stays on the row's remove.
    focus(&mut model, ExposeStop::TargetRemove(1));
    key(&mut model, KeyCode::Enter);
    assert_eq!(draft(&model).targets.len(), 1);
    assert_eq!(model.focus, stop(ExposeStop::TargetRemove(0)));
    key(&mut model, KeyCode::Enter);
    assert!(draft(&model).targets.is_empty());
    assert_eq!(model.focus, stop(ExposeStop::AddDomain));
    // Still Several while the table is empty.
    assert!(PANEL_STOPS(&model).contains(&ExposeStop::HeaderName));
    // Any host asks for pairing with it, and Advanced goes.
    focus(&mut model, ExposeStop::Reach);
    key(&mut model, KeyCode::Right);
    let rule = draft(&model);
    assert!(rule.any_domain && rule.paired_only);
    assert!(!PANEL_STOPS(&model).contains(&ExposeStop::Advanced));
    let out = shot(&mut model);
    assert!(out.contains("HOW THE APP CALLS IT"), "{out}");
}

#[allow(non_snake_case)]
fn PANEL_STOPS(model: &Model) -> Vec<ExposeStop> {
    stops(editor(model))
        .into_iter()
        .filter_map(expose_stop)
        .collect()
}

#[test]
fn advanced_folds_and_its_ticks_answer_space() {
    let mut model = expose(120, 40);
    assert!(!PANEL_STOPS(&model).contains(&ExposeStop::PreserveHost));
    focus(&mut model, ExposeStop::Advanced);
    key(&mut model, KeyCode::Enter);
    assert!(PANEL_STOPS(&model).contains(&ExposeStop::PreserveHost));
    focus(&mut model, ExposeStop::PreserveHost);
    key(&mut model, KeyCode::Char(' '));
    assert!(draft(&model).preserve_host);
    focus(&mut model, ExposeStop::PairedOnly);
    key(&mut model, KeyCode::Char(' '));
    assert!(draft(&model).paired_only);
}

#[test]
fn pair_with_no_port_starts_one_for_any_host() {
    let mut model = expose(120, 40);
    model.app.rules.as_mut().unwrap().exposed_ports.clear();
    model.update(Msg::Tick);
    commands_pair(&mut model, None);
    let e = editor(&model);
    assert!(e.is_new);
    let rule = draft(&model);
    assert_eq!(
        (rule.local_port, rule.any_domain, rule.paired_only),
        (8888, true, true)
    );
    assert_eq!(model.focus, stop(ExposeStop::Pair));
    assert!(model.ui.toast.is_none());
    let out = shot(&mut model);
    assert!(out.contains("Save this port to show its code."), "{out}");
    // Tab goes on into the panel's controls; the panel itself is no stop any more.
    key(&mut model, KeyCode::Tab);
    assert_ne!(model.focus, stop(ExposeStop::Pair));
    assert!(!PANEL_STOPS(&model).contains(&ExposeStop::Pair));
}

#[test]
fn pair_names_a_port_or_says_there_is_none() {
    let mut model = expose(120, 40);
    commands_pair(&mut model, Some(9999));
    assert_eq!(draft(&model).id, "mock-expose-8888");
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Nothing is exposed on port 9999")
    );
    commands_pair(&mut model, Some(4000));
    assert_eq!(draft(&model).id, "mock-expose-4000");
}

#[test]
fn a_port_for_any_host_is_made_and_shown() {
    let mut model = expose(120, 40);
    // No port asks for pairing: the button offers one.
    let rules = model.app.rules.as_mut().unwrap();
    rules.exposed_ports.retain(|p| !p.paired_only);
    model.update(Msg::Tick);
    let out = shot(&mut model);
    assert!(out.contains("No port asks for pairing yet."), "{out}");
    let _ = model.take_requests();
    focus(&mut model, ExposeStop::MakePort);
    key(&mut model, KeyCode::Enter);
    let (_, rules) = sent(&mut model).expect("saved at once");
    let made = rules.exposed_ports.last().unwrap();
    assert_eq!(
        (made.local_port, made.any_domain, made.paired_only),
        (8888, true, true)
    );
    assert_eq!(draft(&model).id, made.id);
    assert!(!editor(&model).is_new);
}

#[test]
fn the_code_takes_an_address_typed_by_hand_and_copies() {
    let mut model = expose(120, 40);
    if let Some(status) = model.app.status.as_mut() {
        status.engine.networks.clear();
    }
    commands_pair(&mut model, None);
    // No network known: Other address… is chosen and the address is typed.
    assert!(PANEL_STOPS(&model).contains(&ExposeStop::Address));
    assert!(!PANEL_STOPS(&model).contains(&ExposeStop::CopyAddress));
    let out = shot(&mut model);
    assert!(out.contains("Enter the address of this"), "{out}");
    focus(&mut model, ExposeStop::Address);
    typed(&mut model, "10.0.0.5");
    let _ = shot(&mut model);
    let e = editor(&model);
    assert_eq!(
        e.expose.qr.as_ref().map(|(link, _)| link.as_str()),
        Some(format!("http://10.0.0.5:8888/proxyboy.gate/pair?token={TOKEN}").as_str())
    );
    focus(&mut model, ExposeStop::CopyEndpoint);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Copied the endpoint")
    );
    focus(&mut model, ExposeStop::CopyAddress);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Copied the pairing address")
    );
}

#[test]
fn the_network_is_chosen_from_the_select() {
    let mut model = expose(120, 40);
    commands_pair(&mut model, None);
    let _ = shot(&mut model);
    let link = |m: &Model| {
        editor(m)
            .expose
            .qr
            .as_ref()
            .map(|(l, _)| l.clone())
            .unwrap()
    };
    assert!(link(&model).starts_with("http://192.168.1.20:8888/"));
    focus(&mut model, ExposeStop::Network);
    key(&mut model, KeyCode::Enter);
    assert!(editor(&model).expose.network.open);
    let labels: Vec<String> = editor(&model)
        .expose
        .network
        .options
        .iter()
        .map(|o| o.label.clone())
        .collect();
    assert_eq!(
        labels,
        [
            "Wi-Fi · 192.168.1.20 (recommended)",
            "VPN · 10.8.0.2",
            "Other address…"
        ]
    );
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    let _ = shot(&mut model);
    assert!(link(&model).starts_with("http://10.8.0.2:8888/"));
    let out = shot(&mut model);
    assert!(out.contains("Only a device on the same VPN"), "{out}");
}

#[test]
fn new_code_and_remove_ask_the_host() {
    let mut model = expose(120, 40);
    commands_pair(&mut model, None);
    let _ = model.take_requests();
    focus(&mut model, ExposeStop::NewCode);
    key(&mut model, KeyCode::Enter);
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::ResetPairingToken)));
    focus(&mut model, ExposeStop::RemoveDevice(0));
    key(&mut model, KeyCode::Enter);
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::RemoveDevice(ip) if ip == "192.168.1.44")));
    // The host's answer: the list without it.
    let list: DeviceList = serde_json::from_value(serde_json::json!({
        "token": TOKEN, "devices": [],
    }))
    .unwrap();
    model.update(Msg::Host(HostResult::DeviceRemoved(Ok(list))));
    let out = shot(&mut model);
    assert!(
        out.contains("No device has paired yet. This Mac never needs to."),
        "{out}"
    );
    model.update(Msg::Host(HostResult::DeviceRemoved(Err("gone".into()))));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Could not remove the device: gone")
    );
}

#[test]
fn clicks_reach_the_form_and_the_panel() {
    let mut model = expose(200, 60);
    // A click on the port field takes the focus.
    let (rect, _) = editor(&model)
        .expose
        .hits
        .iter()
        .find(|(_, s)| *s == ExposeStop::LocalPort)
        .copied()
        .expect("the port field was drawn");
    send(&mut model, click_at(rect.x + 1, rect.y));
    assert_eq!(model.focus, stop(ExposeStop::LocalPort));
    // A click on the paired-only tick ticks it, without the focus.
    let _ = shot(&mut model);
    let (rect, _) = editor(&model)
        .expose
        .hits
        .iter()
        .find(|(_, s)| *s == ExposeStop::PairedOnly)
        .copied()
        .unwrap();
    send(&mut model, click_at(rect.x, rect.y));
    assert!(draft(&model).paired_only);
    assert_eq!(model.focus, stop(ExposeStop::LocalPort));
    // A click on Any host in "Reaches".
    let _ = shot(&mut model);
    let (rect, _) = editor(&model)
        .expose
        .hits
        .iter()
        .find(|(_, s)| *s == ExposeStop::Reach)
        .copied()
        .unwrap();
    send(&mut model, click_at(rect.right() - 3, rect.y));
    assert!(draft(&model).any_domain);
}

#[test]
fn every_stop_of_the_screen_is_reached_by_tab() {
    let mut model = expose(120, 40);
    with_targets(&mut model);
    let all = PANEL_STOPS(&model);
    let mut seen = Vec::new();
    focus(&mut model, ExposeStop::LocalPort);
    for _ in 0..all.len() {
        if let Focus::Screen(ScreenPart::Rule(RuleStop::Expose(s))) = model.focus {
            seen.push(s);
        }
        key(&mut model, KeyCode::Tab);
        let _ = shot(&mut model);
    }
    assert_eq!(seen, all);
}

#[test]
fn pair_brings_the_panel_into_view_when_the_port_has_flows() {
    let mut model = expose(80, 24);
    // Flows that came through the port: the scaffold's rail would keep its last-flows
    // cursor in view; the pair panel shows from its top.
    let tagged: Vec<_> = model
        .flows
        .order
        .iter()
        .rev()
        .take(3)
        .filter_map(|id| model.flows.by_id.get(id).cloned())
        .map(|mut flow| {
            flow.rule_ids = vec!["mock-expose-8888".into()];
            flow
        })
        .collect();
    let _ = model
        .flows
        .apply(vec![proxyboy_core::flow::FlowEvent::Upsert {
            flows: tagged,
        }]);
    // The counts are taken again a second later.
    model.ticks += 2 * crate::model::rules::STEADY_TICKS;
    model.update(Msg::Tick);
    assert!(!model.rules.stats.stat("mock-expose-8888").last.is_empty());
    commands_pair(&mut model, None);
    let out = shot(&mut model);
    let lines: Vec<&str> = out.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains("Scan to pair a device"))
        .expect("the panel's title is on screen");
    assert!(at <= 4, "the panel shows from its top:\n{out}");
    assert!(out.contains('█'), "{out}");
}
