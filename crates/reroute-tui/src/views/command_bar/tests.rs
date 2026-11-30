//! The bar over capture at the three sizes, and its keys: Tab, Up and Down, Enter,
//! Backspace on the tag, Esc, a click and a paste.

use super::*;
use crate::commands::tests::model_with_flows;
use crate::model::ui::{RuleToolView, View};
use crate::msg::{HostRequest, Msg};
use crate::views::frame;
use crate::widgets::test::{click_at, press, press_with, render, theme};
use reroute_logic::theme::{ThemeChoice, ThemeId};

fn send(model: &mut Model, event: Event) {
    model.update(Msg::Term(event));
}

fn key(model: &mut Model, code: KeyCode) {
    send(model, press(code));
}

fn typed(model: &mut Model, text: &str) {
    for c in text.chars() {
        key(model, KeyCode::Char(c));
    }
}

fn open(width: u16, height: u16) -> Model {
    let mut model = model_with_flows(width, height);
    let _ = shot(&mut model);
    send(
        &mut model,
        press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    assert!(model.ui.command_open);
    assert_eq!(model.focus, Focus::CommandBar);
    model
}

/// The bar alone over an empty page, so that what is behind it (other packages' views)
/// does not move its snapshots. The frame draws it the same way, last.
fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    model.frame.hit.clear();
    render(w, h, |f| {
        if model.ui.command_open {
            draw(f, f.area(), model, &t);
        } else {
            frame::draw(f, model, &t);
        }
    })
}

fn line(model: &Model) -> &str {
    &model.command.bar.as_ref().expect("the bar is open").input
}

fn field(model: &Model) -> &str {
    model
        .command
        .bar
        .as_ref()
        .expect("the bar is open")
        .field
        .value()
}

/// Opened empty with a flow focused: its actions, then every verb with its live state.
#[test]
fn opened_empty_at_the_three_sizes() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = model_with_flows(w, h);
        let id = model.flows.order[3];
        let _ = model.ui.select([id], Some(id));
        let _ = shot(&mut model);
        send(
            &mut model,
            press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
        );
        insta::assert_snapshot!(format!("opened_empty_{w}x{h}"), shot(&mut model));
    }
}

/// A partly typed URL: the grammar line, the captured addresses with their counts, how
/// a mock answers, and how many flows the rule would take.
#[test]
fn url_suggestions_at_the_three_sizes() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = open(w, h);
        typed(&mut model, "mock api");
        assert_eq!(line(&model), "mock api");
        let shape = shape(&mut model);
        assert!(shape.rows.iter().any(|r| matches!(r, Row::Url(_))));
        assert!(shape.matching.is_some());
        insta::assert_snapshot!(format!("url_suggestions_{w}x{h}"), shot(&mut model));
    }
}

#[test]
fn a_partial_verb_lists_the_verbs_that_start_so() {
    let mut model = open(120, 40);
    typed(&mut model, "s");
    let shape = shape(&mut model);
    let names: Vec<&str> = shape
        .rows
        .iter()
        .map(|r| match r {
            Row::Verb(info) => info.verb.name(),
            _ => "?",
        })
        .collect();
    assert_eq!(names, ["script", "store", "skip", "settings", "sources"]);
    insta::assert_snapshot!("partial_verb_120x40", shot(&mut model));
}

#[test]
fn tab_completes_the_verb_then_accepts_a_suggestion_and_enter_steps_on() {
    let mut model = open(120, 40);
    typed(&mut model, "mo");
    key(&mut model, KeyCode::Tab);
    assert_eq!(line(&model), "mock ");
    // The verb is a tag now: the field holds what follows it.
    assert_eq!(field(&model), "");
    typed(&mut model, "api");
    let first = match &shape(&mut model).rows[0] {
        Row::Url(s) => s.clone(),
        other => panic!("{other:?}"),
    };
    key(&mut model, KeyCode::Tab);
    assert_eq!(line(&model), format!("mock {}", first.pattern));
    assert_eq!(
        model.command.bar.as_ref().unwrap().picked,
        Some((first.pattern.clone(), first.method.clone()))
    );
    // Enter on a URL with a place after it goes on to that place.
    key(&mut model, KeyCode::Enter);
    assert_eq!(line(&model), format!("mock {} → ", first.pattern));
    assert!(model.ui.command_open);
    // `->` is written as the arrow.
    let mut model = open(120, 40);
    send(&mut model, Event::Paste("redirect a.test -> b.test".into()));
    assert_eq!(line(&model), "redirect a.test → b.test");
}

#[test]
fn tab_completes_a_word_of_a_choice() {
    let mut model = open(120, 40);
    typed(&mut model, "theme d");
    key(&mut model, KeyCode::Tab);
    assert_eq!(line(&model), "theme dark");
    typed(&mut model, "");
    key(&mut model, KeyCode::Enter);
    assert!(!model.ui.command_open);
    assert_eq!(model.theme, ThemeChoice::Theme(ThemeId::Dark));
}

#[test]
fn up_and_down_move_the_highlight_round_and_enter_takes_it() {
    let mut model = open(120, 40);
    let rows = shape(&mut model).rows.len();
    assert_eq!(rows, VERBS.len());
    key(&mut model, KeyCode::Up);
    assert_eq!(shape(&mut model).active, Some(rows - 1));
    // Whatever the modifiers.
    send(&mut model, press_with(KeyCode::Down, KeyModifiers::SHIFT));
    assert_eq!(shape(&mut model).active, Some(0));
    key(&mut model, KeyCode::Down);
    assert_eq!(shape(&mut model).active, Some(1));
    assert!(model.command.bar.as_ref().unwrap().moved);
    // `find` needs its text: Enter starts it, as Tab does.
    key(&mut model, KeyCode::Enter);
    assert_eq!(line(&model), "find ");
    // A verb that needs nothing more runs.
    let mut model = open(120, 40);
    key(&mut model, KeyCode::Enter);
    assert!(!model.ui.command_open);
    assert_eq!(model.ui.view, View::Capture);
}

#[test]
fn backspace_after_the_tag_turns_it_back_into_its_word() {
    let mut model = open(120, 40);
    typed(&mut model, "mock ");
    assert_eq!(field(&model), "");
    for modifiers in [KeyModifiers::NONE, KeyModifiers::ALT, KeyModifiers::CONTROL] {
        send(&mut model, press_with(KeyCode::Backspace, modifiers));
        assert_eq!(line(&model), "mock", "{modifiers:?}");
        assert_eq!(field(&model), "mock");
        typed(&mut model, " ");
        assert_eq!(line(&model), "mock ");
    }
    key(&mut model, KeyCode::Char('x'));
    key(&mut model, KeyCode::Backspace);
    assert_eq!(line(&model), "mock ");
}

#[test]
fn esc_clears_the_line_then_closes_and_the_focus_goes_back() {
    let mut model = open(120, 40);
    typed(&mut model, "trace a");
    key(&mut model, KeyCode::Esc);
    assert!(model.ui.command_open);
    assert_eq!(line(&model), "");
    key(&mut model, KeyCode::Esc);
    assert!(!model.ui.command_open);
    assert!(model.command.bar.is_none());
    assert_eq!(model.focus, Focus::Flows);
    // It opens empty again.
    send(
        &mut model,
        press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    assert_eq!(line(&model), "");
}

#[test]
fn enter_runs_the_line_and_closes_the_bar() {
    let mut model = open(120, 40);
    typed(&mut model, "capture pause");
    key(&mut model, KeyCode::Enter);
    assert!(!model.ui.command_open);
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::SetCapturing(false))));

    // A number jumps to that flow.
    let id = model.flows.order[5];
    send(
        &mut model,
        press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    typed(&mut model, &format!("#{id}"));
    assert!(matches!(
        &shape(&mut model).rows[..],
        [Row::Enter { text, .. }] if *text == format!("jump to flow #{id}")
    ));
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.focused_id, Some(id));

    // Anything else searches, with the find row's field taking the focus.
    send(
        &mut model,
        press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    typed(&mut model, "token");
    key(&mut model, KeyCode::Enter);
    assert!(model.ui.find_open);
    assert_eq!(model.ui.filter.text.text, "token");
    assert_eq!(model.focus, Focus::Find);

    // `mock` alone opens Mocks.
    send(
        &mut model,
        press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    typed(&mut model, "mock");
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
}

#[test]
fn quit_quits() {
    let mut model = open(120, 40);
    typed(&mut model, "quit");
    assert!(matches!(
        &shape(&mut model).rows[..],
        [Row::Enter { text, command: None }] if text == QUIT_LABEL
    ));
    key(&mut model, KeyCode::Enter);
    assert!(model.quit);
}

#[test]
fn install_cli_asks_the_host_and_says_how_it_went() {
    let mut model = open(120, 40);
    typed(&mut model, "Install  cli");
    assert!(matches!(
        &shape(&mut model).rows[..],
        [Row::Enter { text, command: None }] if text == "Install the reroute command"
    ));
    key(&mut model, KeyCode::Enter);
    assert!(!model.ui.command_open && !model.quit);
    // The open bar also asked for the store's keys (`store <key>` suggests them).
    let requests: Vec<HostRequest> = model
        .take_requests()
        .into_iter()
        .filter(|r| !matches!(r, HostRequest::KvList))
        .collect();
    assert!(matches!(requests[..], [HostRequest::InstallCli]));
    // Away from the Connect screen, the answer is a toast in the card's words.
    model.update(Msg::Host(crate::msg::HostResult::CliInstalled(Err(
        "/usr/local/bin is not writable.".into(),
    ))));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Could not install: /usr/local/bin is not writable.")
    );
    model.update(Msg::Host(crate::msg::HostResult::CliInstalled(Ok(
        "/usr/local/bin/reroute".into(),
    ))));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Installed /usr/local/bin/reroute")
    );
}

#[test]
fn a_click_on_a_row_accepts_it_and_a_click_outside_closes() {
    let mut model = open(120, 40);
    let _ = shot(&mut model);
    let rect = model
        .frame
        .hit
        .rect(Target::CommandRow(2))
        .expect("the third row is drawn");
    send(&mut model, click_at(rect.x + 2, rect.y));
    assert_eq!(line(&model), "mock ");
    let _ = shot(&mut model);
    // On the panel's chrome: it stays open.
    let panel = model.frame.hit.rect(Target::CommandBar).unwrap();
    send(&mut model, click_at(panel.x, panel.y));
    assert!(model.ui.command_open);
    let bottom = model.size.1 - 1;
    send(&mut model, click_at(0, bottom));
    assert!(!model.ui.command_open);
}

#[test]
fn a_paste_goes_into_the_field_on_one_line() {
    let mut model = open(120, 40);
    send(&mut model, Event::Paste("layout\nbottom".into()));
    assert_eq!(line(&model), "layout bottom");
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.detail_layout,
        crate::model::ui::DetailLayout::Bottom
    );
}

#[test]
fn the_ctrl_k_closes_it_and_ctrl_q_still_quits() {
    let mut model = open(120, 40);
    typed(&mut model, "mock ");
    send(
        &mut model,
        press_with(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    assert!(!model.ui.command_open);
    let mut model = open(120, 40);
    send(
        &mut model,
        press_with(KeyCode::Char('q'), KeyModifiers::CONTROL),
    );
    assert!(model.quit);
}
