//! Rule screens driven as the terminal drives them: `Msg::Term` events into the model,
//! host answers back, the frame drawn into a `TestBackend` (ARCHITECTURE.md D10).

use super::*;
use crate::model::rules::{Choice, RuleEditor};
use crate::model::ui::RuleToolView;
use crate::msg::{HostRequest, HostResult, Msg};
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, redact_clock, render, theme};
use crossterm::event::{KeyCode, KeyModifiers};
use proxyboy_core::rules::MockRule;
use proxyboy_core::Rules;

fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    redact_clock(&render(w, h, |f| crate::views::frame::draw(f, model, &t)))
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

fn stop(stop: RuleStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(stop))
}

/// Mocks open at `width` x `height` with the mock's rules, drawn once so the mouse has
/// its map.
fn mocks(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    // Three mocks, the last switched off, and the first answered four of the flows.
    let rules = model.app.rules.as_mut().unwrap();
    let first = rules.mocks[0].clone();
    let mut second = proxyboy_logic::drafts::new_mock_rule("m-login".into());
    second.name = "Login".into();
    second.matcher.method = "POST".into();
    second.matcher.url = "*://api.shop.test/v1/login".into();
    // Saved mocks have their files (WP12): a managed file without a path is a new one.
    second.target = proxyboy_core::rules::MockTarget::File {
        path: "/mocks/m-login.json".into(),
        managed: true,
    };
    let mut third = proxyboy_logic::drafts::new_mock_rule("m-images".into());
    third.enabled = false;
    third.matcher.url = "*://cdn.shop.test/*.png".into();
    third.target = proxyboy_core::rules::MockTarget::Directory {
        path: "/srv/images/".into(),
    };
    rules.mocks.extend([second, third]);
    let tagged: Vec<_> = model
        .flows
        .order
        .iter()
        .rev()
        .take(4)
        .filter_map(|id| model.flows.by_id.get(id).cloned())
        .map(|mut flow| {
            flow.rule_ids = vec![first.id.clone()];
            flow
        })
        .collect();
    let _ = model
        .flows
        .apply(vec![proxyboy_core::flow::FlowEvent::Upsert {
            flows: tagged,
        }]);
    ctrl(&mut model, '1');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    let _ = shot(&mut model);
    // The mock's file read as the screen opened (WP12) is not what these tests ask.
    let _ = model.take_requests();
    model
}

fn editor(model: &Model) -> &RuleEditor<MockRule> {
    match &model.rules.shown {
        Some(Shown::Mock(e)) => e,
        other => panic!("not Mocks: {other:?}"),
    }
}

fn saved(model: &Model) -> &[MockRule] {
    &model.app.rules.as_ref().unwrap().mocks
}

fn draft(model: &Model) -> &MockRule {
    editor(model).draft.as_ref().expect("a draft")
}

fn is_dirty(model: &Model) -> bool {
    editor(model).dirty(saved(model))
}

fn pending(model: &Model) -> bool {
    editor(model).pending(model.ui.pending_leave().is_some())
}

/// The tagged save sent, with its rules; the host has not answered yet.
fn sent(model: &mut Model) -> (u64, Rules) {
    let mut asked = model.take_requests();
    // A mock's managed file is written before its rule is saved (WP12).
    let write = asked.iter().find_map(|r| match r {
        HostRequest::WriteMockFileTagged(id, _, extension, tag) => {
            Some((format!("/mocks/{id}.{extension}"), *tag))
        }
        _ => None,
    });
    if let Some((path, tag)) = write {
        model.update(Msg::Host(HostResult::MockFileWrittenTagged(tag, Ok(path))));
        asked = model.take_requests();
    }
    asked
        .into_iter()
        .find_map(|r| match r {
            HostRequest::SaveRulesTagged(rules, tag) => Some((tag, rules)),
            _ => None,
        })
        .expect("a save of the screen's")
}

fn answer(model: &mut Model, tag: u64, ok: bool) {
    let result = if ok {
        Ok(test::status(1))
    } else {
        Err("disk full".to_string())
    };
    model.update(Msg::Host(HostResult::RulesSavedTagged(tag, result)));
}

/// Into the URL field, the text replaced by `url`.
fn type_url(model: &mut Model, url: &str) {
    model.focus = stop(RuleStop::Url);
    // Ctrl+U clears the field in tui-input; it is no window key.
    ctrl(model, 'u');
    typed(model, url);
}

#[test]
fn mocks_at_80x24() {
    let mut model = mocks(80, 24);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn mocks_at_120x40() {
    let mut model = mocks(120, 40);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn mocks_at_200x60() {
    let mut model = mocks(200, 60);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn the_unsaved_bar_at_80x24() {
    let mut model = mocks(80, 24);
    type_url(&mut model, "*://api.shop.test/v2/*");
    key(&mut model, KeyCode::Esc);
    key(&mut model, KeyCode::Esc);
    assert!(pending(&model));
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn it_opens_on_the_first_rule_and_the_status_bar_counts() {
    let mut model = mocks(120, 40);
    assert_eq!(draft(&model).id, saved(&model)[0].id);
    assert!(!is_dirty(&model) && !model.ui.has_leave_guard());
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
    assert!(super::status(&model).contains(" on · "));
    // The remembered rule is shown again next time.
    key(&mut model, KeyCode::Down);
    let second = saved(&model)[1].id.clone();
    assert_eq!(draft(&model).id, second);
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Capture);
    assert!(model.rules.shown.is_none());
    ctrl(&mut model, '1');
    assert_eq!(draft(&model).id, second);
}

#[test]
fn ctrl_n_starts_a_rule_and_ctrl_s_saves_it_once_the_host_has() {
    let mut model = mocks(120, 40);
    let before = saved(&model).len();
    ctrl(&mut model, 'n');
    assert!(editor(&model).is_new && is_dirty(&model));
    assert!(model.ui.has_leave_guard());
    let screen = shot(&mut model);
    assert!(screen.contains("new mock") && screen.contains("not saved yet"));
    assert!(screen.contains("[ Discard ]") && !screen.contains("[ Duplicate ]"));

    // A mock without its URL says so and is not saved.
    ctrl(&mut model, 's');
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Enter the URL this mock should match")
    );
    assert!(model.take_requests().is_empty());

    type_url(&mut model, "*://api.shop.test/v2/cart");
    assert_eq!(draft(&model).matcher.url, "*://api.shop.test/v2/cart");
    // Ctrl+S from inside the field: the window's key, not the field's.
    ctrl(&mut model, 's');
    let (tag, rules) = sent(&mut model);
    assert_eq!(rules.mocks.len(), before + 1);
    // The list shows it at once; the draft is new until the host has saved it.
    assert_eq!(saved(&model).len(), before + 1);
    assert!(editor(&model).is_new);
    answer(&mut model, tag, true);
    assert!(!editor(&model).is_new && !is_dirty(&model));
    assert!(!model.ui.has_leave_guard());
    assert_eq!(
        model.ui.tool_selection.get(&RuleToolView::Mock),
        Some(&draft(&model).id)
    );
    // Save went with the edits; the keyboard stays in the field.
    assert!(!shot(&mut model).contains("[ Save  Ctrl+S ]"));
    assert_eq!(model.focus, stop(RuleStop::Url));
}

#[test]
fn an_edit_makes_save_appear_and_the_method_select_edits_the_draft() {
    let mut model = mocks(120, 40);
    let method = draft(&model).matcher.method.clone();
    model.focus = stop(RuleStop::Method);
    key(&mut model, KeyCode::Enter);
    assert!(editor(&model).method.open);
    assert!(super::typing(&model));
    key(&mut model, KeyCode::Char('G'));
    key(&mut model, KeyCode::Enter);
    assert_eq!(draft(&model).matcher.method, "OPTIONS");
    assert_ne!(method, "OPTIONS");
    assert!(is_dirty(&model));
    assert!(shot(&mut model).contains("[ Save  Ctrl+S ]"));
    // The match count and the sample follow the draft.
    model.focus = stop(RuleStop::Sample);
    typed(&mut model, "https://elsewhere.test/");
    assert!(shot(&mut model).contains("no match"));

    // Save by its button.
    model.focus = stop(RuleStop::Save);
    key(&mut model, KeyCode::Enter);
    let (tag, rules) = sent(&mut model);
    assert_eq!(rules.mocks[0].matcher.method, "OPTIONS");
    answer(&mut model, tag, true);
    assert!(!is_dirty(&model));
    // Save went: the keyboard goes back to the list.
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
}

#[test]
fn leaving_with_unsaved_edits_asks_and_discard_leaves() {
    let mut model = mocks(120, 40);
    let url = draft(&model).matcher.url.clone();
    type_url(&mut model, "*://api.shop.test/v2/*");
    assert!(model.ui.has_leave_guard());
    // Esc leaves the field first, then would leave the screen: the bar asks.
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
    assert!(!pending(&model));
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    assert!(pending(&model));
    assert_eq!(model.focus, stop(RuleStop::Unsaved(Choice::Save)));
    assert!(shot(&mut model).contains("This mock has unsaved edits."));
    // Right walks the bar; Discard drops the edits and goes on to capture.
    key(&mut model, KeyCode::Right);
    assert_eq!(model.focus, stop(RuleStop::Unsaved(Choice::Discard)));
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(saved(&model)[0].matcher.url, url);
    assert!(!model.ui.has_leave_guard());
    assert!(model
        .take_requests()
        .iter()
        .all(|r| !matches!(r, HostRequest::SaveRulesTagged(..))));
}

#[test]
fn stay_keeps_the_edits_and_save_saves_then_leaves() {
    let mut model = mocks(120, 40);
    type_url(&mut model, "*://api.shop.test/v2/*");
    // Another view by its key waits too.
    ctrl(&mut model, '0');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    assert!(pending(&model));
    // Stay, by a click.
    let _ = shot(&mut model);
    let stay = model
        .frame
        .hit
        .rect(crate::model::frame::Target::Rule(
            crate::model::rules::RuleHit::Stop(RuleStop::Unsaved(Choice::Stay)),
        ))
        .unwrap();
    send(&mut model, click_at(stay.x + 1, stay.y));
    assert!(!pending(&model) && is_dirty(&model));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    assert!(model.ui.pending_leave().is_none());
    // The bar went: the keyboard is back on the list.
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));

    // Asked again, Save saves, and capture opens once the host has saved.
    key(&mut model, KeyCode::Esc);
    assert!(pending(&model));
    key(&mut model, KeyCode::Enter);
    let (tag, rules) = sent(&mut model);
    assert_eq!(rules.mocks[0].matcher.url, "*://api.shop.test/v2/*");
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    answer(&mut model, tag, true);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(saved(&model)[0].matcher.url, "*://api.shop.test/v2/*");
}

#[test]
fn another_rule_waits_for_the_bar_and_a_second_ctrl_n_too() {
    let mut model = mocks(120, 40);
    let first = draft(&model).id.clone();
    type_url(&mut model, "*://api.shop.test/v2/*");
    model.focus = Focus::Screen(ScreenPart::RuleList);
    key(&mut model, KeyCode::Down);
    assert_eq!(draft(&model).id, first);
    assert!(pending(&model));
    // Discard shows the rule asked for.
    model.focus = stop(RuleStop::Unsaved(Choice::Discard));
    key(&mut model, KeyCode::Enter);
    assert_eq!(draft(&model).id, saved(&model)[1].id);
    assert!(!is_dirty(&model));

    // A new rule is unsaved: a second Ctrl+N asks; Stay keeps it.
    ctrl(&mut model, 'n');
    assert!(editor(&model).is_new && !pending(&model));
    ctrl(&mut model, 'n');
    assert!(pending(&model));
    model.focus = stop(RuleStop::Unsaved(Choice::Stay));
    key(&mut model, KeyCode::Enter);
    assert!(editor(&model).is_new && !pending(&model));
}

#[test]
fn delete_removes_at_once_and_shows_the_next_and_a_new_rule_is_discarded() {
    let mut model = mocks(120, 40);
    let before: Vec<String> = saved(&model).iter().map(|r| r.id.clone()).collect();
    assert!(before.len() >= 2);
    model.focus = stop(RuleStop::Remove);
    key(&mut model, KeyCode::Enter);
    let (tag, rules) = sent(&mut model);
    assert_eq!(rules.mocks.len(), before.len() - 1);
    assert!(rules.mocks.iter().all(|r| r.id != before[0]));
    assert_eq!(draft(&model).id, before[1]);
    answer(&mut model, tag, true);
    assert_eq!(draft(&model).id, before[1]);

    // A new rule's Discard drops it, nothing is saved.
    ctrl(&mut model, 'n');
    let _ = shot(&mut model);
    let discard = model
        .frame
        .hit
        .rect(crate::model::frame::Target::Rule(
            crate::model::rules::RuleHit::Stop(RuleStop::Remove),
        ))
        .unwrap();
    send(&mut model, click_at(discard.x + 1, discard.y));
    assert!(!editor(&model).is_new);
    assert_eq!(draft(&model).id, before[1]);
    // Nothing saved; the mock shown again reads its file (WP12).
    assert!(model
        .take_requests()
        .iter()
        .all(|r| matches!(r, HostRequest::ReadTextFile(_))));
}

#[test]
fn a_failed_save_keeps_the_edits_once_the_rules_are_read_back() {
    let mut model = mocks(120, 40);
    let old = model.app.rules.clone().unwrap();
    type_url(&mut model, "*://api.shop.test/v2/*");
    ctrl(&mut model, 's');
    let (tag, _) = sent(&mut model);
    answer(&mut model, tag, false);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Could not save rules: disk full")
    );
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::GetRules)));
    model.update(Msg::Host(HostResult::Rules(Ok(old))));
    assert_eq!(draft(&model).matcher.url, "*://api.shop.test/v2/*");
    assert!(is_dirty(&model) && model.ui.has_leave_guard());
    assert_eq!(editor(&model).writing, 0);
}

#[test]
fn the_title_names_the_rule_and_escape_keeps_the_old_name() {
    let mut model = mocks(120, 40);
    let name = draft(&model).name.clone();
    model.focus = stop(RuleStop::Title);
    key(&mut model, KeyCode::Enter);
    assert!(editor(&model).renaming.is_some() && super::typing(&model));
    typed(&mut model, "Search");
    key(&mut model, KeyCode::Esc);
    assert_eq!(draft(&model).name, name);
    // One Esc: still on the screen, the title back.
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    assert!(editor(&model).renaming.is_none());

    key(&mut model, KeyCode::Enter);
    ctrl(&mut model, 'u');
    typed(&mut model, "Search");
    key(&mut model, KeyCode::Enter);
    assert_eq!(draft(&model).name, "Search");
    assert!(is_dirty(&model));
    assert!(shot(&mut model).contains("Search on "));
    // Tab out of the field keeps what was typed; an empty name is no name.
    key(&mut model, KeyCode::Enter);
    ctrl(&mut model, 'u');
    key(&mut model, KeyCode::Tab);
    assert_eq!(draft(&model).name, "Untitled");
}

#[test]
fn the_switches_apply_at_once_and_are_no_unsaved_edit() {
    let mut model = mocks(120, 40);
    let on = saved(&model)[0].enabled;
    key(&mut model, KeyCode::Char(' '));
    let (tag, rules) = sent(&mut model);
    assert_eq!(rules.mocks[0].enabled, !on);
    assert_eq!(draft(&model).enabled, !on);
    assert!(!is_dirty(&model));
    answer(&mut model, tag, true);
    // The tool's switch, by a click.
    let _ = shot(&mut model);
    let toggle = model
        .frame
        .hit
        .rect(crate::model::frame::Target::Rule(
            crate::model::rules::RuleHit::Stop(RuleStop::ToolSwitch),
        ))
        .unwrap();
    send(&mut model, click_at(toggle.x + 1, toggle.y));
    let (_, rules) = sent(&mut model);
    assert!(!rules.mocks_enabled);
    assert_eq!(super::status(&model), "mocks are switched off");
}

#[test]
fn a_flow_actions_draft_opens_as_a_new_rule() {
    let mut model = mocks(120, 40);
    let mut rule = proxyboy_logic::drafts::new_mock_rule("from-flow".into());
    rule.matcher.url = "*://api.shop.test/a".into();
    let _ = model.ui.open_tool_view(
        RuleToolView::Mock,
        crate::model::ui::ToolTarget {
            draft: Some(crate::model::ui::ToolDraft::Mock {
                rule,
                content: "{}".into(),
            }),
            ..Default::default()
        },
    );
    model.update(Msg::Tick);
    assert_eq!(draft(&model).id, "from-flow");
    assert!(editor(&model).is_new && is_dirty(&model));
    assert!(model.ui.tool_request.is_none());
    assert!(editor(&model).request.is_some());
}

#[test]
fn every_rule_tool_draws_its_screen_and_tabs_through_it() {
    for (n, tool) in [
        ('1', RuleToolView::Mock),
        ('2', RuleToolView::Redirect),
        ('3', RuleToolView::Script),
        ('4', RuleToolView::Expose),
    ] {
        let mut model = test::model(120, 40);
        ctrl(&mut model, n);
        assert_eq!(model.ui.view, View::Rule(tool), "Ctrl+{n}");
        let screen = shot(&mut model);
        let title = match tool {
            RuleToolView::Mock => "Mocks",
            RuleToolView::Redirect => "Redirects",
            RuleToolView::Script => "Scripting",
            RuleToolView::Expose => "Exposed ports",
        };
        assert!(screen.contains(title), "{title}:\n{screen}");
        // A tool whose package has not landed names its panel's placeholder.
        let own = match tool {
            RuleToolView::Mock => specs::MOCK.tool_panel.is_some(),
            RuleToolView::Redirect => specs::REDIRECT.tool_panel.is_some(),
            RuleToolView::Script => specs::SCRIPT.tool_panel.is_some(),
            RuleToolView::Expose => specs::EXPOSE.tool_panel.is_some(),
        };
        assert!(own || screen.contains("(WP1"), "{title} names its panel");
        // Tab walks every stop of the screen and comes back round.
        let all = crate::views::tab_order::stops(&model);
        assert!(all.contains(&stop(RuleStop::Title)));
        assert_eq!(
            all.contains(&stop(RuleStop::Url)),
            tool != RuleToolView::Expose
        );
        for _ in 0..all.len() {
            key(&mut model, KeyCode::Tab);
        }
        assert_eq!(model.ui.view, View::Rule(tool));
    }
}

#[test]
fn the_match_select_tells_its_mode_in_the_status_bar() {
    let mut model = mocks(120, 40);
    let _ = shot(&mut model);
    model.focus = stop(RuleStop::Mode);
    assert_eq!(
        crate::views::status_bar::focus_hint(&model).as_deref(),
        Some("* is any text, ? is one character.")
    );
    assert!(shot(&mut model).contains("* is any text, ? is one character."));
}

#[test]
fn the_status_bars_save_saves_without_edits_and_the_key_does_not() {
    let mut model = mocks(120, 40);
    let _ = shot(&mut model);
    assert!(!is_dirty(&model));
    let _ = model.take_requests();
    ctrl(&mut model, 's');
    assert!(model.take_requests().is_empty());
    let at = model
        .frame
        .hit
        .rect(crate::model::frame::Target::Status(
            crate::model::StatusStop::Hint(crate::actions::Action::Save),
        ))
        .expect("the save hint is drawn");
    send(&mut model, crate::widgets::test::click_at(at.x, at.y));
    let (_, rules) = sent(&mut model);
    assert_eq!(rules.mocks.len(), saved(&model).len());
}
