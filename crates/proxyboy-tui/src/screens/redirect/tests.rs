//! The Redirects panel driven as the terminal drives it: `Msg::Term` events into the
//! model, the engine's previews answered as `host.rs` would, the frame drawn into a
//! `TestBackend` (ARCHITECTURE.md D10).

use super::*;
use crate::model::ui::{RuleToolView, View};
use crate::msg::{HostRequest, Msg};
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render, theme};
use crossterm::event::{KeyCode, KeyModifiers};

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

fn at(s: RedirectStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(RuleStop::Redirect(s)))
}

fn editor(model: &Model) -> &RuleEditor<RedirectRule> {
    match &model.rules.shown {
        Some(Shown::Redirect(e)) => e,
        other => panic!("not Redirects: {other:?}"),
    }
}

fn draft(model: &Model) -> &RedirectRule {
    editor(model).draft.as_ref().expect("a draft")
}

fn sent(model: &Model) -> Option<Result<String, String>> {
    try_it::shown_sent(&editor(model).redirect).cloned()
}

fn shown_url(model: &Model) -> Option<String> {
    try_it::flow(&editor(model).redirect).map(|f| f.url.clone())
}

/// The loop's ticks go by until the fields have rested; the previews asked are answered
/// as `host.rs` answers them, with the engine's code.
fn rest(model: &mut Model) {
    for _ in 0..3 {
        model.update(Msg::Tick);
    }
    answer(model);
}

fn answer(model: &mut Model) {
    for request in model.take_requests() {
        if let HostRequest::PreviewRedirect(rule, url) = request {
            let result = proxyboy_core::rules::redirect::preview(&rule, &url);
            model.update(Msg::Host(HostResult::RedirectPreview(result)));
        }
    }
}

/// Redirects open at `width` x `height` on the mock's redirect (search on
/// api.shop.example.com to localhost:3000), drawn once so the mouse has its map, the
/// preview answered.
fn redirects(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    // Two searches the redirect sent elsewhere, and a flow it does not take.
    let search = |id: u64, path: &str| {
        let mut flow =
            crate::model::flows::test_data::flow(id, "api.shop.example.com", "https", Some(200));
        flow.path = path.into();
        flow.url = format!("https://api.shop.example.com{path}");
        flow.rule_ids = vec!["mock-redirect-search".into()];
        flow
    };
    let other =
        crate::model::flows::test_data::flow(4, "static.shop.example.com", "https", Some(200));
    let _ = model
        .flows
        .apply(vec![proxyboy_core::flow::FlowEvent::Upsert {
            flows: vec![
                search(2, "/v1/search/?page=1&sort=4"),
                search(3, "/v1/search/phones?q=pixel"),
                other,
            ],
        }]);
    ctrl(&mut model, '2');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Redirect));
    let _ = shot(&mut model);
    rest(&mut model);
    model
}

/// Into a part's field, its text replaced by `text`.
fn fill(model: &mut Model, s: RedirectStop, text: &str) {
    model.focus = at(s);
    // Ctrl+U clears the field in tui-input; it is no window key.
    ctrl(model, 'u');
    typed(model, text);
}

#[test]
fn redirects_at_80x24() {
    let mut model = redirects(80, 24);
    // The column scrolled to the try-it preview.
    model.focus = at(RedirectStop::Picker);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn redirects_at_120x40() {
    let mut model = redirects(120, 40);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn redirects_at_200x60() {
    let mut model = redirects(200, 60);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn the_panel_shows_the_parts_and_the_engines_answer() {
    let mut model = redirects(120, 40);
    let screen = shot(&mut model);
    for text in [
        "SEND IT TO",
        "PART",
        "ARRIVES AS",
        "LEAVES AS (EMPTY KEEPS IT)",
        "scheme",
        "localhost",
        "3000",
        "Keep the original Host header",
        "TRY IT ON A CAPTURED FLOW",
        "asked",
        "sent",
    ] {
        assert!(screen.contains(text), "{text} in\n{screen}");
    }
    let url = shown_url(&model).expect("a search flow matches");
    assert!(url.starts_with("https://api.shop.example.com/v1/search/"));
    let expected = url.replacen("https://api.shop.example.com", "http://localhost:3000", 1);
    assert_eq!(sent(&model), Some(Ok(expected)));
}

#[test]
fn tab_goes_from_the_match_through_the_parts_to_the_picker() {
    let mut model = redirects(120, 40);
    model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Sample));
    let mut seen = Vec::new();
    for _ in 0..8 {
        key(&mut model, KeyCode::Tab);
        seen.push(model.focus);
    }
    assert_eq!(
        &seen[..7],
        [
            RedirectStop::Scheme,
            RedirectStop::Host,
            RedirectStop::Port,
            RedirectStop::Path,
            RedirectStop::Query,
            RedirectStop::PreserveHost,
            RedirectStop::Picker,
        ]
        .map(at)
    );
    key(&mut model, KeyCode::BackTab);
    key(&mut model, KeyCode::BackTab);
    assert_eq!(model.focus, at(RedirectStop::PreserveHost));
}

#[test]
fn a_url_in_the_host_field_is_split_over_the_empty_fields_as_it_is_left() {
    let mut model = redirects(120, 40);
    fill(&mut model, RedirectStop::Scheme, "");
    fill(&mut model, RedirectStop::Port, "");
    fill(
        &mut model,
        RedirectStop::Host,
        "https://staging.test:8443/v2?x=1",
    );
    assert_eq!(draft(&model).to_host, "https://staging.test:8443/v2?x=1");
    assert!(crate::views::tab_order::typing(&model));
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, at(RedirectStop::Port));
    let rule = draft(&model);
    assert_eq!(
        (
            rule.to_scheme.as_str(),
            rule.to_host.as_str(),
            rule.to_port,
            rule.to_path.as_str(),
            rule.to_query.as_str()
        ),
        ("https", "staging.test", Some(8443), "/v2", "x=1")
    );
    // The fields show the draft again.
    assert_eq!(editor(&model).redirect.fields[0].text(), "https");
    assert_eq!(editor(&model).redirect.fields[2].text(), "8443");
}

#[test]
fn the_host_field_splits_its_url_as_the_terminal_loses_the_focus() {
    let mut model = redirects(120, 40);
    fill(&mut model, RedirectStop::Host, "https://staging.test/v2");
    send(&mut model, Event::FocusLost);
    let rule = draft(&model);
    assert_eq!(
        (rule.to_host.as_str(), rule.to_path.as_str()),
        ("staging.test", "/v2")
    );
    assert_eq!(model.focus, at(RedirectStop::Host));
}

#[test]
fn a_paste_into_a_field_edits_the_draft() {
    let mut model = redirects(120, 40);
    model.focus = at(RedirectStop::Path);
    send(&mut model, Event::Paste("/v2/".into()));
    assert_eq!(draft(&model).to_path, "/v2/");
    assert!(editor(&model).dirty(&model.app.rules.as_ref().unwrap().redirects));
}

#[test]
fn the_port_field_keeps_digits_and_the_box_keeps_the_host_header() {
    let mut model = redirects(120, 40);
    fill(&mut model, RedirectStop::Port, "80a8");
    assert_eq!(draft(&model).to_port, Some(808));
    assert_eq!(editor(&model).redirect.fields[2].text(), "808");
    typed(&mut model, "99");
    assert_eq!(draft(&model).to_port, Some(65535));
    assert_eq!(editor(&model).redirect.fields[2].text(), "65535");

    assert!(!draft(&model).preserve_host);
    model.focus = at(RedirectStop::PreserveHost);
    assert!(!crate::views::tab_order::typing(&model));
    key(&mut model, KeyCode::Char(' '));
    assert!(draft(&model).preserve_host);
    key(&mut model, KeyCode::Enter);
    assert!(!draft(&model).preserve_host);
}

#[test]
fn the_preview_follows_the_fields_once_they_rest() {
    let mut model = redirects(120, 40);
    let url = shown_url(&model).unwrap();
    let before = sent(&model);
    fill(&mut model, RedirectStop::Scheme, "HTTPS");
    // Until the fields rest, the old answer stays.
    model.update(Msg::Tick);
    assert!(model
        .take_requests()
        .iter()
        .all(|r| !matches!(r, HostRequest::PreviewRedirect(..))));
    assert_eq!(sent(&model), before);
    rest(&mut model);
    let expected = url.replacen("https://api.shop.example.com", "https://localhost:3000", 1);
    assert_eq!(sent(&model), Some(Ok(expected)));
    // The preview is of the draft as it would be saved: the scheme lower-cased.
    assert!(shot(&mut model).contains("https://localhost:3000"));
}

#[test]
fn an_answer_to_an_older_question_is_dropped() {
    let mut model = redirects(120, 40);
    fill(&mut model, RedirectStop::Host, "one.test");
    for _ in 0..3 {
        model.update(Msg::Tick);
    }
    let first = model.take_requests();
    // The fields moved on before the engine answered.
    fill(&mut model, RedirectStop::Host, "two.test");
    for request in first {
        if let HostRequest::PreviewRedirect(rule, url) = request {
            let result = proxyboy_core::rules::redirect::preview(&rule, &url);
            model.update(Msg::Host(HostResult::RedirectPreview(result)));
        }
    }
    assert!(!matches!(sent(&model), Some(Ok(s)) if s.contains("one.test")));
    rest(&mut model);
    assert!(matches!(sent(&model), Some(Ok(s)) if s.contains("two.test:3000")));
}

#[test]
fn another_flow_picked_shows_its_own_answer() {
    let mut model = redirects(120, 40);
    let offered = editor(&model).redirect.offered.len();
    assert!(offered >= 2, "{offered} search flows on offer");
    let first = shown_url(&model).unwrap();
    model.focus = at(RedirectStop::Picker);
    key(&mut model, KeyCode::Enter);
    assert!(editor(&model).redirect.picker.open);
    assert!(shot(&mut model).contains("✓ #"));
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    assert!(!editor(&model).redirect.picker.open);
    let second = editor(&model).redirect.offered[1].clone();
    assert_eq!(editor(&model).redirect.chosen, Some(second.id));
    if second.url != first {
        // Not the other flow's answer: waiting for this one's.
        assert_eq!(sent(&model), None);
        assert!(shot(&mut model).contains("sent  …"));
    }
    rest(&mut model);
    let expected = second
        .url
        .replacen("https://api.shop.example.com", "http://localhost:3000", 1);
    assert_eq!(sent(&model), Some(Ok(expected)));
    // Escape closes the open list and goes no further.
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Esc);
    assert!(!editor(&model).redirect.picker.open);
    assert_eq!(model.focus, at(RedirectStop::Picker));
}

#[test]
fn no_matching_flow_says_so_and_has_no_picker() {
    let mut model = redirects(120, 40);
    model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Url));
    ctrl(&mut model, 'u');
    typed(&mut model, "https://nowhere.test/*");
    rest(&mut model);
    assert_eq!(shown_url(&model), None);
    assert_eq!(sent(&model), None);
    let screen = shot(&mut model);
    assert!(screen.contains("None of the captured flows matches this redirect yet."));
    assert!(!crate::screens::rules::stops(&model).contains(&at(RedirectStop::Picker)));
    // "Arrives as" follows the match.
    assert!(screen.contains("nowhere.test"));
}

#[test]
fn save_with_the_focus_in_the_host_field_saves_it_split() {
    let mut model = redirects(120, 40);
    fill(&mut model, RedirectStop::Scheme, "");
    fill(&mut model, RedirectStop::Port, "");
    fill(&mut model, RedirectStop::Host, " http://x.test/v2 ");
    ctrl(&mut model, 's');
    let (tag, rules) = model
        .take_requests()
        .into_iter()
        .find_map(|r| match r {
            HostRequest::SaveRulesTagged(rules, tag) => Some((tag, rules)),
            _ => None,
        })
        .expect("saved");
    let saved = &rules.redirects[0];
    assert_eq!(
        (
            saved.to_scheme.as_str(),
            saved.to_host.as_str(),
            saved.to_port,
            saved.to_path.as_str()
        ),
        ("http", "x.test", None, "/v2")
    );
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        tag,
        Ok(test::status(1)),
    )));
    assert!(!editor(&model).dirty(&model.app.rules.as_ref().unwrap().redirects));
    assert_eq!(draft(&model).to_host, "x.test");
}

#[test]
fn a_new_redirect_fills_its_target_and_saves() {
    let mut model = redirects(120, 40);
    ctrl(&mut model, 'n');
    assert!(editor(&model).is_new);
    assert!(shot(&mut model).contains("None of the captured flows matches this redirect yet."));
    // Without a target it says what is missing.
    model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Url));
    typed(&mut model, "https://api.shop.example.com/v1/*");
    ctrl(&mut model, 's');
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Fill at least one \"leaves as\" field")
    );
    fill(&mut model, RedirectStop::Host, "staging.test");
    rest(&mut model);
    assert!(matches!(sent(&model), Some(Ok(s)) if s.starts_with("https://staging.test/v1/")));
    ctrl(&mut model, 's');
    let saved = model.take_requests().into_iter().find_map(|r| match r {
        HostRequest::SaveRulesTagged(rules, _) => Some(rules),
        _ => None,
    });
    let saved = saved.expect("saved");
    assert_eq!(saved.redirects.len(), 2);
    assert_eq!(saved.redirects[1].to_host, "staging.test");
}

#[test]
fn a_click_takes_a_field_and_ticks_the_box() {
    let mut model = redirects(120, 40);
    let hit = |model: &Model, s: RedirectStop| {
        model
            .frame
            .hit
            .rect(Target::Rule(RuleHit::Stop(RuleStop::Redirect(s))))
            .expect("drawn")
    };
    let path = hit(&model, RedirectStop::Path);
    send(&mut model, click_at(path.x + 1, path.y));
    assert_eq!(model.focus, at(RedirectStop::Path));
    typed(&mut model, "/v9");
    assert_eq!(draft(&model).to_path, "/v9");
    let _ = shot(&mut model);
    let check = hit(&model, RedirectStop::PreserveHost);
    send(&mut model, click_at(check.x, check.y));
    assert!(draft(&model).preserve_host);
    // The picker opens on a click, and a click elsewhere closes it.
    let _ = shot(&mut model);
    let picker = hit(&model, RedirectStop::Picker);
    send(&mut model, click_at(picker.x + 1, picker.y));
    assert!(editor(&model).redirect.picker.open);
    let _ = shot(&mut model);
    send(&mut model, click_at(0, 0));
    assert!(!editor(&model).redirect.picker.open);
}
