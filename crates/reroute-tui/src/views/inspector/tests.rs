//! The inspector's snapshots at the three sizes (a JSON answer and an HTML one), its
//! keys (tabs, folding, the find box, the Esc chain) and a 5 MB body drawn in time.

use crossterm::event::{KeyCode, KeyModifiers};
use reroute_core::flow::BodyData;
use reroute_core::FlowDetail;
use reroute_logic::format::header_value;
use reroute_logic::mock_traffic::{Mock, MockOptions};

use super::*;
use crate::model::inspector::{RequestPart, ResponsePart, Stop};
use crate::model::ui::DetailLayout;
use crate::msg::{HostResult, Msg};
use crate::views::{frame, test};
use crate::widgets::json_tree::RowKind;
use crate::widgets::test::{press, press_with, render, theme};

/// `--mock --seed 40 --quiet`: forty flows of every kind, no live traffic.
fn mock() -> Mock {
    Mock::new(
        MockOptions {
            seed: 40,
            quiet: true,
            ..MockOptions::default()
        },
        1_700_000_000_000,
    )
}

fn content_type(detail: &FlowDetail) -> String {
    header_value(&detail.response_headers, "content-type").unwrap_or_default()
}

fn has_text_body(detail: &FlowDetail, min: usize) -> bool {
    detail
        .response_body
        .as_ref()
        .and_then(|b| b.text.as_deref())
        .is_some_and(|t| t.len() > min)
}

/// The flow is chosen on one tick and asked for on the next.
fn ticks(model: &mut Model) {
    model.update(Msg::Tick);
    model.update(Msg::Tick);
}

/// The host's answers to what the model asked for, from the mock.
fn answer(model: &mut Model, mock: &Mock) {
    for request in model.take_requests() {
        if let HostRequest::GetFlow(id) = request {
            model.update(Msg::Host(HostResult::FlowDetail {
                id,
                detail: mock.get_flow(id).map(Box::new),
            }));
        }
    }
}

/// The model of `--mock --seed 40 --quiet` at `width` x `height` with the first flow `pick`
/// accepts focused and its detail loaded.
fn with_flow(width: u16, height: u16, pick: impl Fn(&FlowDetail) -> bool) -> (Model, Mock, u64) {
    let mut model = test::model(width, height);
    let mock = mock();
    model.flows = crate::model::flows::Flows::default();
    let events = mock
        .events()
        .try_recv()
        .expect("the mock replays its flows");
    let _ = model.flows.apply(events);
    let id = model
        .flows
        .order
        .iter()
        .copied()
        .find(|id| mock.get_flow(*id).is_some_and(|d| pick(&d)))
        .expect("the mock has such a flow");
    let _ = model.ui.select([id], Some(id));
    ticks(&mut model);
    answer(&mut model, &mock);
    assert!(model.inspector.detail.is_some(), "the detail arrived");
    (model, mock, id)
}

fn json(width: u16, height: u16) -> (Model, Mock, u64) {
    with_flow(width, height, |d| {
        content_type(d).contains("json") && has_text_body(d, 40)
    })
}

fn html(width: u16, height: u16) -> (Model, Mock, u64) {
    with_flow(width, height, |d| {
        content_type(d).contains("html") && has_text_body(d, 40)
    })
}

/// The local clock (`12:04:11.208`) as a fixed text, so the snapshots do not depend on
/// the time zone of the machine.
fn redact_clock(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let shape = "dd:dd:dd.ddd";
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let fits = i + shape.len() <= chars.len()
            && shape.chars().zip(&chars[i..]).all(|(s, c)| match s {
                'd' => c.is_ascii_digit(),
                other => other == *c,
            });
        if fits {
            out.push_str("hh:mm:ss.mmm");
            i += shape.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    redact_clock(&render(w, h, |f| frame::draw(f, model, &t)))
}

fn send(model: &mut Model, code: KeyCode) {
    model.update(Msg::Term(press(code)));
}

fn send_with(model: &mut Model, code: KeyCode, modifiers: KeyModifiers) {
    model.update(Msg::Term(press_with(code, modifiers)));
}

/// Puts the keys on the inspector's pane at `stop`, as Tab and a click would.
fn focus_at(model: &mut Model, stop: Stop) {
    model.focus = stops(model)[0];
    model.inspector.stop = stop;
}

// ---------------------------------------------------------------- snapshots

#[test]
fn a_json_answer_at_80x24() {
    let (mut model, _, _) = json(80, 24);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn a_json_answer_at_120x40() {
    let (mut model, _, _) = json(120, 40);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn a_json_answer_at_200x60() {
    let (mut model, _, _) = json(200, 60);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn an_html_answer_at_80x24() {
    let (mut model, _, _) = html(80, 24);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn an_html_answer_at_120x40() {
    let (mut model, _, _) = html(120, 40);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn an_html_answer_at_200x60() {
    let (mut model, _, _) = html(200, 60);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn below_the_table_at_200x60_with_the_find_box_open() {
    let (mut model, _, _) = json(200, 60);
    let _ = model.ui.set_detail_layout(DetailLayout::Bottom);
    ticks(&mut model);
    answer(&mut model, &mock());
    focus_at(&mut model, Stop::Content);
    let _ = shot(&mut model);
    // The right pane is the answer's.
    model.focus = Focus::Inspector(InspectorTab::Response);
    send_with(&mut model, KeyCode::Char('f'), KeyModifiers::CONTROL);
    for ch in "id".chars() {
        send(&mut model, KeyCode::Char(ch));
    }
    insta::assert_snapshot!(shot(&mut model));
}

// ---------------------------------------------------------------- keys

#[test]
fn nothing_selected_says_so_and_another_flow_is_asked_for() {
    let mut model = test::model(120, 40);
    model.update(Msg::Tick);
    let out = shot(&mut model);
    assert!(out.contains("Select a flow to inspect it"));
    let (mut model, _, id) = json(120, 40);
    let next = model
        .flows
        .order
        .iter()
        .copied()
        .find(|o| *o != id)
        .unwrap();
    let _ = model.ui.select([next], Some(next));
    model.update(Msg::Tick);
    assert!(model.take_requests().is_empty(), "asked on the next tick");
    model.update(Msg::Tick);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::GetFlow(asked)] if *asked == next
    ));
    // The previous flow stays until the next one comes.
    assert_eq!(model.inspector.detail.as_ref().unwrap().summary.id, id);
}

#[test]
fn tab_walks_the_inspector_and_the_arrows_choose_tabs_and_parts() {
    let (mut model, _, _) = json(120, 40);
    let _ = shot(&mut model);
    // Tab from the inspector's line lands on its first stop: the close button.
    model.focus = Focus::Splitter(crate::model::Split::Inspector);
    send(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, Focus::Inspector(InspectorTab::Response));
    assert_eq!(model.inspector.stop, Stop::Close);
    // The banner's Open rule (an exposed port carried this flow), the actions, then the
    // pane's rows, the find box and the body.
    use crate::model::inspector::Act;
    let walk = [
        Stop::OpenRule(0),
        Stop::Action(Act::Mock),
        Stop::Action(Act::Redirect),
        Stop::Action(Act::Script),
        Stop::Action(Act::Diff),
        Stop::Tabs,
        Stop::Parts,
        Stop::Find,
        Stop::Content,
    ];
    assert_eq!(inner_stops(&model, Pane::Response)[1..], walk);
    for expected in walk {
        send(&mut model, KeyCode::Tab);
        assert_eq!(model.inspector.stop, expected);
    }
    // Past the content, Tab leaves the inspector for the status bar.
    send(&mut model, KeyCode::Tab);
    assert!(matches!(model.focus, Focus::StatusBar(_)));
    // Shift+Tab comes back to the content, the pane's last stop.
    send_with(&mut model, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(model.inspector.stop, Stop::Content);

    focus_at(&mut model, Stop::Tabs);
    send(&mut model, KeyCode::Right);
    assert_eq!(model.inspector.tab, InspectorTab::Cookies);
    assert_eq!(model.focus, Focus::Inspector(InspectorTab::Cookies));
    send(&mut model, KeyCode::Left);
    send(&mut model, KeyCode::Left);
    assert_eq!(model.inspector.tab, InspectorTab::Request);
    // The row of parts: headers, query, body, raw.
    send(&mut model, KeyCode::Tab);
    assert_eq!(model.inspector.stop, Stop::Parts);
    send(&mut model, KeyCode::Right);
    assert_eq!(model.inspector.parts.request, RequestPart::Query);
    send(&mut model, KeyCode::Left);
    send(&mut model, KeyCode::Left);
    assert_eq!(model.inspector.parts.request, RequestPart::Raw);
    let out = shot(&mut model);
    assert!(out.contains("HTTP/1.1") || out.contains(" HTTP/"), "{out}");
    // Wrapping round the tabs.
    model.inspector.stop = Stop::Tabs;
    send(&mut model, KeyCode::Left);
    send(&mut model, KeyCode::Left);
    assert_eq!(model.inspector.tab, InspectorTab::Auth);
}

#[test]
fn the_tree_folds_and_unfolds() {
    let (mut model, _, _) = json(120, 40);
    focus_at(&mut model, Stop::Parts);
    // body, tree.
    send(&mut model, KeyCode::Right);
    assert_eq!(model.inspector.parts.response, ResponsePart::Tree);
    let _ = shot(&mut model);
    send(&mut model, KeyCode::Tab);
    send(&mut model, KeyCode::Tab);
    assert_eq!(model.inspector.stop, Stop::Content);
    let rows = model.inspector.tree.rows().len();
    assert!(rows > 1);
    // The root closes with Left and opens with Enter.
    send(&mut model, KeyCode::Left);
    assert_eq!(model.inspector.tree.rows().len(), 1);
    assert!(matches!(
        model.inspector.tree.rows()[0].kind,
        RowKind::Container { open: false, .. }
    ));
    send(&mut model, KeyCode::Enter);
    assert_eq!(model.inspector.tree.rows().len(), rows);
    send(&mut model, KeyCode::Char(' '));
    assert_eq!(model.inspector.tree.rows().len(), 1);
    send(&mut model, KeyCode::Right);
    assert_eq!(model.inspector.tree.rows().len(), rows);
    // `j` moves the selection; the tree has the focus, so the row is marked.
    send(&mut model, KeyCode::Char('j'));
    assert_eq!(model.inspector.tree.selected, 1);
    // Leaving the tree for the body and coming back starts it over.
    model.inspector.stop = Stop::Parts;
    send(&mut model, KeyCode::Left);
    assert!(model.inspector.tree.rows().is_empty());
}

#[test]
fn the_find_box_counts_and_steps_both_ways() {
    let (mut model, _, _) = json(120, 40);
    focus_at(&mut model, Stop::Content);
    send_with(&mut model, KeyCode::Char('f'), KeyModifiers::CONTROL);
    let pane = Pane::Response.at();
    assert!(model.inspector.finds[pane].open);
    assert_eq!(model.inspector.stop, Stop::Find);
    assert!(crate::views::tab_order::typing(&model));
    send(&mut model, KeyCode::Char('"'));
    let count = model.inspector.codes[pane].match_count();
    assert!(count > 2, "quotes in a JSON body");
    let out = shot(&mut model);
    assert!(out.contains(&format!("1/{count}")), "{out}");
    send(&mut model, KeyCode::Enter);
    assert_eq!(model.inspector.codes[pane].current(), Some(1));
    send_with(&mut model, KeyCode::Enter, KeyModifiers::SHIFT);
    assert_eq!(model.inspector.codes[pane].current(), Some(0));
    // Up from the first wraps to the last; Down back to the first.
    send(&mut model, KeyCode::Up);
    assert_eq!(model.inspector.codes[pane].current(), Some(count - 1));
    send(&mut model, KeyCode::Down);
    assert_eq!(model.inspector.codes[pane].current(), Some(0));
    // A table filters its rows and counts without steps.
    model.inspector.stop = Stop::Tabs;
    send(&mut model, KeyCode::Left);
    send(&mut model, KeyCode::Left);
    assert_eq!(model.inspector.tab, InspectorTab::Summary);
    let out = shot(&mut model);
    assert!(out.contains("find in summary"), "{out}");
}

#[test]
fn esc_goes_back_one_step_at_a_time_inside_the_inspector() {
    let (mut model, _, id) = json(120, 40);
    focus_at(&mut model, Stop::Content);
    // A code view keeps Escape: nothing goes.
    send(&mut model, KeyCode::Esc);
    assert_eq!(model.ui.selected(), [id]);
    assert_eq!(model.inspector.stop, Stop::Content);
    // In the find field Esc closes the box, and goes no further.
    send_with(&mut model, KeyCode::Char('f'), KeyModifiers::CONTROL);
    send(&mut model, KeyCode::Char('a'));
    send(&mut model, KeyCode::Esc);
    let pane = Pane::Response.at();
    assert!(!model.inspector.finds[pane].open);
    assert_eq!(model.inspector.finds[pane].query(), "");
    assert_eq!(model.inspector.stop, Stop::Find);
    assert_eq!(model.ui.selected(), [id]);
    assert!(matches!(model.focus, Focus::Inspector(_)));
    // On the closed box it is the window's: the selection goes, and the flow with it.
    send(&mut model, KeyCode::Esc);
    assert!(model.ui.selected().is_empty());
    assert!(model.inspector.detail.is_none());
    let out = shot(&mut model);
    assert!(out.contains("Select a flow to inspect it"));
}

#[test]
fn the_close_button_puts_the_inspector_away_until_a_row_is_chosen() {
    let (mut model, _, _) = json(120, 40);
    focus_at(&mut model, Stop::Close);
    send(&mut model, KeyCode::Enter);
    assert!(model.ui.detail_closed);
    assert!(model.inspector.mounted.is_none());
    assert_eq!(model.focus, Focus::Flows);
}

#[test]
fn a_click_on_a_tab_chooses_it_and_takes_the_keys() {
    let (mut model, _, _) = json(120, 40);
    let _ = shot(&mut model);
    let rect = model
        .inspector
        .hits
        .iter()
        .find(|(_, hit)| *hit == Hit::Tabs(Pane::Response))
        .map(|(r, _)| *r)
        .unwrap();
    // "Summary" is the first label.
    model.update(Msg::Term(crate::widgets::test::click_at(rect.x, rect.y)));
    assert_eq!(model.inspector.tab, InspectorTab::Summary);
    assert_eq!(model.focus, Focus::Inspector(InspectorTab::Summary));
    assert_eq!(model.inspector.stop, Stop::Tabs);
}

/// A flow whose answer is 5 MB of JSON: once its detail is in, a frame of it draws in
/// a few tens of milliseconds on the TestBackend. The limit is 500 ms, for a busy runner
/// (see `a_5_mb_body_draws_quickly` in code_view.rs).
#[test]
fn a_5_mb_body_draws_quickly() {
    let (mut model, mock, id) = json(200, 60);
    let item = "{\"id\": 123456, \"name\": \"a fairly ordinary product name\", \"ok\": true}";
    let mut text = String::from("[");
    while text.len() < 5 * 1024 * 1024 {
        text.push_str(item);
        text.push(',');
    }
    text.push_str(item);
    text.push(']');
    let mut detail = mock.get_flow(id).unwrap();
    detail.response_body = Some(BodyData {
        size: text.len() as u64,
        text: Some(text),
        base64: None,
        truncated: false,
    });
    // Another flow first, so this one is asked for again.
    let other = model
        .flows
        .order
        .iter()
        .copied()
        .find(|o| *o != id)
        .unwrap();
    let _ = model.ui.select([other], Some(other));
    ticks(&mut model);
    let _ = model.take_requests();
    let _ = model.ui.select([id], Some(id));
    ticks(&mut model);
    let _ = model.take_requests();
    model.update(Msg::Host(HostResult::FlowDetail {
        id,
        detail: Some(Box::new(detail)),
    }));
    let t = theme();
    let started = std::time::Instant::now();
    let out = render(200, 60, |f| frame::draw(f, &mut model, &t));
    let took = started.elapsed();
    assert!(out.contains("\"name\": \"a fairly"), "{out}");
    assert!(
        took.as_millis() < 500,
        "the frame took {} ms",
        took.as_millis()
    );
}
