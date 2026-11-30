//! A run of the keyboard through the real `update`, as the loop feeds it: every key a
//! `Msg::Term` through `event_loop::step`, every host call answered by the fixture's
//! host and fed back as `Msg::Host`, the tick where the app waits on time. A test of the
//! model and the views; no engine runs.

use crossterm::event::{KeyCode, KeyModifiers};

use super::fixture::{ctrl, key, shot, started, typed, FakeHost};
use crate::model::inspector::Stop;
use crate::model::rules::{RuleStop, Shown};
use crate::model::ui::{DetailLayout, RuleToolView, View};
use crate::model::{Focus, InspectorTab, Model, ScreenPart};
use crate::msg::Msg;
use crate::widgets::test::press_with;

/// Tab until `done`, at most `max` times; the stops passed are returned for the message.
fn tab_until(
    model: &mut Model,
    host: &mut FakeHost,
    max: usize,
    done: impl Fn(&Model) -> bool,
) -> Vec<Focus> {
    let mut walked = vec![model.focus];
    for _ in 0..max {
        if done(model) {
            return walked;
        }
        key(model, host, KeyCode::Tab);
        // Drawn between keys, as the loop draws when dirty: the mouse map and the views'
        // sizes follow.
        let _ = shot(model);
        walked.push(model.focus);
    }
    assert!(done(model), "Tab never got there: {walked:?}");
    walked
}

fn shown_url(model: &Model) -> Option<String> {
    model
        .inspector
        .detail
        .as_ref()
        .map(|d| d.summary.url.clone())
}

#[test]
fn a_session_at_the_keyboard() {
    let (mut model, mut host) = started(120, 40);
    assert_eq!(model.flows.order.len(), 40);
    assert_eq!(model.focus, Focus::Flows);
    assert_eq!(model.ui.view, View::Capture);

    // Ctrl+K, a command, Enter: the inspector goes below the table.
    ctrl(&mut model, &mut host, 'k');
    assert!(model.ui.command_open);
    assert_eq!(model.focus, Focus::CommandBar);
    typed(&mut model, &mut host, "layout bottom");
    key(&mut model, &mut host, KeyCode::Enter);
    assert!(!model.ui.command_open);
    assert_eq!(model.ui.detail_layout, DetailLayout::Bottom);
    assert_eq!(model.focus, Focus::Flows);
    let _ = shot(&mut model);

    // Ctrl+F and a word: the table keeps the flows that have it.
    ctrl(&mut model, &mut host, 'f');
    assert!(model.ui.find_open);
    assert_eq!(model.focus, Focus::Find);
    typed(&mut model, &mut host, "cart");
    assert_eq!(model.ui.filter.text.text, "cart");
    let screen = shot(&mut model);
    let rows = model.visible.ids().to_vec();
    assert!(
        !rows.is_empty() && rows.len() < 40,
        "{} rows for cart",
        rows.len()
    );
    assert!(screen.contains("cart"));

    // Tab from the find row reaches the table, past its column headers and edges; Down
    // chooses the first row, and the inspector asks for it on the tick after.
    tab_until(&mut model, &mut host, 40, |m| m.focus == Focus::Flows);
    key(&mut model, &mut host, KeyCode::Down);
    let first = rows[0];
    assert_eq!(model.ui.selected(), [first]);
    host.send(&mut model, Msg::Tick);
    host.send(&mut model, Msg::Tick);
    assert!(host.asked.iter().any(|a| a == "GetFlow"));
    let url = shown_url(&model).expect("the detail arrived");
    assert_eq!(url, model.flows.by_id[&first].url);
    assert!(url.contains("cart"), "{url}");

    // Tab into the inspector to its row of tabs; Right walks the tabs.
    tab_until(&mut model, &mut host, 20, |m| {
        matches!(m.focus, Focus::Inspector(_)) && m.inspector.stop == Stop::Tabs
    });
    let mut tabs = vec![model.inspector.tab];
    for _ in 0..4 {
        key(&mut model, &mut host, KeyCode::Right);
        let _ = shot(&mut model);
        tabs.push(model.inspector.tab);
        assert_eq!(model.focus, Focus::Inspector(model.inspector.tab));
    }
    let mut seen = tabs.clone();
    seen.sort_by_key(|t| *t as u8);
    seen.dedup();
    assert_eq!(seen.len(), 5, "every tab once: {tabs:?}");
    assert!(seen.contains(&InspectorTab::Cookies) && seen.contains(&InspectorTab::Auth));

    // The Esc chain: out of the inspector, then the selection goes; capture stays.
    let mut chain = Vec::new();
    for _ in 0..3 {
        key(&mut model, &mut host, KeyCode::Esc);
        chain.push((model.focus, model.ui.selected().len()));
    }
    assert_eq!(model.ui.view, View::Capture);
    assert!(model.ui.selected().is_empty(), "{chain:?}");

    // Ctrl+1, Ctrl+N, the URL typed, Ctrl+S: a new mock saved through the host.
    let before = host_rules(&model).mocks.len();
    ctrl(&mut model, &mut host, '1');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    ctrl(&mut model, &mut host, 'n');
    assert!(mock_editor(&model).is_new);
    assert!(model.ui.has_leave_guard());
    let _ = shot(&mut model);
    tab_until(&mut model, &mut host, 20, |m| {
        m.focus == Focus::Screen(ScreenPart::Rule(RuleStop::Url))
    });
    typed(&mut model, &mut host, "*://api.shop.example.com/v1/cart/*");
    ctrl(&mut model, &mut host, 's');
    assert!(host.asked.iter().any(|a| a == "WriteMockFileTagged"));
    assert!(host.asked.iter().any(|a| a == "SaveRulesTagged"));
    let rules = host_rules(&model);
    assert_eq!(rules.mocks.len(), before + 1);
    let saved = rules.mocks.last().unwrap();
    assert_eq!(saved.matcher.url, "*://api.shop.example.com/v1/cart/*");
    assert!(!mock_editor(&model).is_new);
    assert!(!model.ui.has_leave_guard());

    // Esc goes back one step at a time: out of the field to the list, then to capture.
    key(&mut model, &mut host, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
    key(&mut model, &mut host, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(model.focus, Focus::Flows);
    // The new mock is in the strip and the find text is still on.
    let screen = shot(&mut model);
    assert!(screen.contains("mock 2 on"), "{screen}");
    insta::assert_snapshot!("after_the_session", screen);

    ctrl(&mut model, &mut host, 'q');
    assert!(model.quit);
}

#[test]
fn ctrl_q_quits_from_inside_a_field() {
    let (mut model, mut host) = started(80, 24);
    ctrl(&mut model, &mut host, 'k');
    typed(&mut model, &mut host, "qu");
    host.send(
        &mut model,
        Msg::Term(press_with(KeyCode::Char('q'), KeyModifiers::CONTROL)),
    );
    assert!(model.quit);
}

fn host_rules(model: &Model) -> &proxyboy_core::Rules {
    model.app.rules.as_ref().expect("the rules are loaded")
}

fn mock_editor(model: &Model) -> &crate::model::rules::RuleEditor<proxyboy_core::rules::MockRule> {
    match &model.rules.shown {
        Some(Shown::Mock(e)) => e,
        _ => panic!("Mocks is not shown"),
    }
}
