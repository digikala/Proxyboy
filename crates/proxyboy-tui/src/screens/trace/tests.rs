//! Trace driven the way the terminal drives it: `Msg::Term` events into the model, the
//! frame drawn into a `TestBackend` (ARCHITECTURE.md D10).

use super::*;
use crate::model::frame::MenuItem;
use crate::model::trace::{DetailStop, FilterStop};
use crate::model::ui::View;
use crate::msg::{HostRequest, Msg};
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, redact_clock, render, theme};
use crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use proxyboy_core::flow::{FlowEvent, FlowState, FlowTag};
use proxyboy_core::{TraceLevel, TraceLine};
use serde_json::json;

const T0: u64 = 1_700_000_000_000;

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

fn shift(model: &mut Model, code: KeyCode) {
    send(model, press_with(code, KeyModifiers::SHIFT));
}

fn ctrl(model: &mut Model, c: char) {
    send(model, press_with(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn typed(model: &mut Model, text: &str) {
    for c in text.chars() {
        key(model, KeyCode::Char(c));
    }
}

fn mouse(model: &mut Model, kind: MouseEventKind, at: Rect) {
    send(
        model,
        Event::Mouse(MouseEvent {
            kind,
            column: at.x,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        }),
    );
}

fn line(id: u64, level: TraceLevel, tag: Option<&str>, message: &str) -> TraceLine {
    TraceLine {
        id,
        time: T0 + id * 1000,
        level,
        tag: tag.map(Into::into),
        message: message.into(),
        data: None,
        client: "192.168.1.44".into(),
        client_addr: "192.168.1.44:52011".into(),
    }
}

/// A checkout traced by the app: lines between the calls they led to, in place of the
/// mock's flows.
fn add_trace(model: &mut Model) {
    model.flows = Default::default();
    let flow = |id: u64, path: &str, status: Option<u16>| {
        let mut f = crate::model::flows::test_data::flow(id, "api.shop.test", "https", status);
        f.path = path.into();
        f.url = format!("https://api.shop.test{path}");
        f.started_at = T0 + id * 1000;
        f.duration_ms = status.map(|_| 42);
        f
    };
    let mut cart = flow(102, "/cart", Some(200));
    cart.method = "POST".into();
    let mut pay = flow(105, "/pay", None);
    pay.state = FlowState::Failed;
    pay.error = Some("connection reset".into());
    let mut offers = flow(107, "/offers", Some(200));
    offers.tags = vec![FlowTag::Mock];
    let mut data = line(104, TraceLevel::Debug, Some("pay"), "");
    data.data = Some(json!({"total": 42.5, "items": [{"sku": "a", "qty": 2}]}));
    data.message = crate::model::trace::js_stringify(data.data.as_ref().unwrap());
    let mut declined = line(106, TraceLevel::Error, Some("pay"), "card declined");
    declined.data = Some(json!({"code": "card_declined"}));
    model.update(Msg::Flows(vec![
        FlowEvent::Upsert {
            flows: vec![cart, pay, offers],
        },
        FlowEvent::TraceLines {
            lines: vec![
                line(101, TraceLevel::Info, Some("flags"), "new checkout is on"),
                line(103, TraceLevel::Warn, None, "cart slow"),
                data,
                declined,
                line(108, TraceLevel::Info, Some("checkout"), "checkout done"),
            ],
        },
    ]));
}

/// Trace open at `width` x `height` with the checkout traced, drawn once.
fn trace(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    add_trace(&mut model);
    ctrl(&mut model, '6');
    assert_eq!(model.ui.view, View::Trace);
    assert_eq!(model.focus, LIST);
    let _ = shot(&mut model);
    model
}

fn selected(model: &Model) -> (Vec<u64>, Option<u64>) {
    (model.ui.selected().to_vec(), model.ui.focused_id)
}

fn row_rect(model: &Model, id: u64) -> Rect {
    model
        .trace
        .hits
        .iter()
        .find(|(_, hit)| *hit == TraceHit::Row(id))
        .map(|(rect, _)| *rect)
        .unwrap_or_else(|| panic!("row {id} is drawn"))
}

fn hit_rect(model: &Model, want: &TraceHit) -> Rect {
    model
        .trace
        .hits
        .iter()
        .find(|(_, hit)| hit == want)
        .map(|(rect, _)| *rect)
        .unwrap_or_else(|| panic!("{want:?} is drawn"))
}

/// The ids of the rows the list shows.
fn rows(model: &Model) -> Vec<u64> {
    model.trace.rows().iter().map(|r| r.id()).collect()
}

// --------------------------------------------------------------------------- snapshots

#[test]
fn trace_at_80x24() {
    let mut model = trace(80, 24);
    let _ = model.ui.select([104], Some(104));
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn trace_at_120x40() {
    let mut model = trace(120, 40);
    let _ = model.ui.select([104], Some(104));
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn trace_at_200x60() {
    let mut model = trace(200, 60);
    let _ = model.ui.select([104], Some(104));
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn a_failed_flow_in_the_detail_and_the_dropped_lines_note() {
    let mut model = trace(120, 40);
    model.app.settings = Some(proxyboy_core::Settings {
        accept_trace_lines: false,
        ..Default::default()
    });
    let at = row_rect(&model, 105);
    send(&mut model, click_at(at.x + 2, at.y));
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn nothing_captured_tells_how_to_send_a_line() {
    let mut model = Model::default();
    model.app.status = Some(test::status(1));
    model.size = (100, 30);
    ctrl(&mut model, '6');
    let out = shot(&mut model);
    assert!(out.contains("Nothing captured yet."), "{out}");
    assert!(out.contains("curl -d 'checkout started' http://127.0.0.1:9090/trace"));
    assert!(out.contains("Select a line to read it in full"));
    assert!(out.contains("0 trace lines · the newest 10,000 are kept"));
}

// ----------------------------------------------------------------------------- filters

#[test]
fn the_text_filter_narrows_the_rows_and_esc_goes_back_one_step() {
    let mut model = trace(120, 40);
    let _ = model.ui.select([101], Some(101));
    ctrl(&mut model, 'f');
    assert_eq!(model.focus, FILTERS);
    assert_eq!(model.trace.filter_stop, FilterStop::Text);
    typed(&mut model, "cart");
    assert_eq!(model.ui.trace_filter.text, "cart");
    assert_eq!(rows(&model), [102, 103]);
    let out = shot(&mut model);
    assert!(out.contains("1 of 5 trace lines"), "{out}");
    // Letters are typed, not keys of the list or the window.
    typed(&mut model, " j");
    assert_eq!(model.ui.trace_filter.text, "cart j");
    assert_eq!(selected(&model), (vec![101], Some(101)));
    // Esc: the text goes, the keyboard stays.
    key(&mut model, KeyCode::Esc);
    assert!(model.ui.trace_filter.text.is_empty());
    assert_eq!(model.focus, FILTERS);
    assert_eq!(rows(&model).len(), 8);
    // Then out of the field to the list, then off Trace, then the selection goes.
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, LIST);
    assert_eq!(model.ui.view, View::Trace);
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(model.ui.selected(), [101]);
    key(&mut model, KeyCode::Esc);
    assert!(model.ui.selected().is_empty());
}

#[test]
fn the_trace_command_fills_the_field_and_a_paste_goes_in() {
    let mut model = test::model(120, 40);
    add_trace(&mut model);
    crate::views::frame::run_command(
        &mut model,
        proxyboy_logic::command::Command::Trace { text: "pay".into() },
    );
    let _ = shot(&mut model);
    assert_eq!(model.trace.text.text(), "pay");
    assert_eq!(rows(&model), [104, 105, 106]);
    ctrl(&mut model, 'f');
    send(&mut model, Event::Paste("ment".into()));
    assert_eq!(model.ui.trace_filter.text, "payment");
    // The clear button takes the text and gives the keyboard to the list.
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.trace.filter_stop, FilterStop::Clear);
    key(&mut model, KeyCode::Enter);
    assert!(model.ui.trace_filter.text.is_empty());
    assert_eq!(model.focus, LIST);
}

#[test]
fn chips_and_the_show_choice_by_keys_and_clicks() {
    let mut model = trace(120, 40);
    // Tab from the top bar's last stop lands on the Show choice.
    model.focus = FILTERS;
    entered(&mut model, true);
    assert_eq!(model.trace.filter_stop, FilterStop::Show);
    key(&mut model, KeyCode::Right);
    assert!(!model.ui.trace_filter.show_requests);
    assert_eq!(rows(&model), [101, 103, 104, 106, 108]);
    key(&mut model, KeyCode::Left);
    assert!(model.ui.trace_filter.show_requests);
    // The level chips: debug, info …; Space switches one off.
    key(&mut model, KeyCode::Tab);
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.trace.filter_stop, FilterStop::Level(TraceLevel::Info));
    key(&mut model, KeyCode::Char(' '));
    assert_eq!(
        model.ui.trace_filter.levels,
        [TraceLevel::Debug, TraceLevel::Warn, TraceLevel::Error]
    );
    assert!(!rows(&model).contains(&101));
    // A click on a tag chip picks it and leaves the keyboard where it was.
    let _ = shot(&mut model);
    let pay = hit_rect(&model, &TraceHit::Filter(FilterStop::Tag("pay".into())));
    send(&mut model, click_at(pay.x + 1, pay.y));
    assert_eq!(model.ui.trace_filter.tags, ["pay"]);
    assert_eq!(model.trace.filter_stop, FilterStop::Level(TraceLevel::Info));
    assert_eq!(rows(&model), [102, 104, 105, 106, 107]);
    // `all` drops the tags; Shift+Tab walks back and leaves the part at its start.
    let _ = shot(&mut model);
    let all = hit_rect(&model, &TraceHit::Filter(FilterStop::TagAll));
    send(&mut model, click_at(all.x, all.y));
    assert!(model.ui.trace_filter.tags.is_empty());
    for _ in 0..2 {
        shift(&mut model, KeyCode::BackTab);
    }
    assert_eq!(model.trace.filter_stop, FilterStop::Show);
    shift(&mut model, KeyCode::BackTab);
    assert!(matches!(model.focus, Focus::TopBar(_)));
    // The Show choice by a click.
    let _ = shot(&mut model);
    let lines = hit_rect(&model, &TraceHit::Show(1));
    send(&mut model, click_at(lines.x + 1, lines.y));
    assert!(!model.ui.trace_filter.show_requests);
}

// --------------------------------------------------------------------------- the list

#[test]
fn arrows_and_vim_keys_select_and_enter_opens_a_flow() {
    let mut model = trace(120, 40);
    key(&mut model, KeyCode::Down);
    assert_eq!(selected(&model), (vec![101], Some(101)));
    key(&mut model, KeyCode::Char('j'));
    key(&mut model, KeyCode::Down);
    assert_eq!(selected(&model), (vec![103], Some(103)));
    key(&mut model, KeyCode::Char('k'));
    assert_eq!(selected(&model), (vec![102], Some(102)));
    // Enter on a line does nothing; Shift+↓ extends.
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.view, View::Trace);
    shift(&mut model, KeyCode::Down);
    assert_eq!(selected(&model), (vec![103, 104], Some(104)));
    let out = shot(&mut model);
    assert!(out.contains("2 selected · 5 trace lines"), "{out}");
    ctrl(&mut model, 'a');
    assert_eq!(model.ui.selected().len(), 8);
    // Delete removes the selection through the host.
    let _ = model.take_requests();
    key(&mut model, KeyCode::Delete);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::ClearFlows(Some(ids))] if ids.len() == 8
    ));
    assert!(model.ui.selected().is_empty());
    // Enter on a flow opens it in capture.
    let _ = model.ui.select([105], Some(105));
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(model.focus, Focus::Flows);
    assert_eq!(selected(&model), (vec![105], Some(105)));
}

#[test]
fn the_page_keys_scroll_without_moving_the_selection() {
    let mut model = test::model(120, 40);
    let lines: Vec<TraceLine> = (0..300)
        .map(|n| line(1000 + n, TraceLevel::Info, None, "tick"))
        .collect();
    model.update(Msg::Flows(vec![FlowEvent::TraceLines { lines }]));
    ctrl(&mut model, '6');
    let _ = shot(&mut model);
    // A new list starts at its end.
    let end = model.trace.offset;
    assert!(end > 0);
    key(&mut model, KeyCode::Home);
    assert_eq!(model.trace.offset, 0);
    key(&mut model, KeyCode::Char(' '));
    let page = model.trace.offset;
    assert!(page > 0);
    shift(&mut model, KeyCode::Char(' '));
    assert_eq!(model.trace.offset, 0);
    key(&mut model, KeyCode::Char('G'));
    assert_eq!(model.trace.offset, end);
    key(&mut model, KeyCode::Char('g'));
    assert_eq!(model.trace.offset, 0);
    assert!(model.ui.selected().is_empty());
    // The wheel over the list.
    let list = model.trace.list_area;
    mouse(&mut model, MouseEventKind::ScrollDown, list);
    assert_eq!(model.trace.offset, 3);
}

#[test]
fn clicks_select_and_a_double_click_opens_a_flow() {
    let mut model = trace(120, 40);
    let at = row_rect(&model, 101);
    send(&mut model, click_at(at.x + 2, at.y));
    assert_eq!(selected(&model), (vec![101], Some(101)));
    // A double click on a line stays.
    send(&mut model, click_at(at.x + 2, at.y));
    assert_eq!(model.ui.view, View::Trace);
    // Shift selects the range from the focused row.
    let at = row_rect(&model, 103);
    send(
        &mut model,
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: at.x + 2,
            row: at.y,
            modifiers: KeyModifiers::SHIFT,
        }),
    );
    assert_eq!(selected(&model), (vec![101, 102, 103], Some(101)));
    let at = row_rect(&model, 102);
    send(&mut model, click_at(at.x + 2, at.y));
    send(&mut model, click_at(at.x + 2, at.y));
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(selected(&model), (vec![102], Some(102)));
}

#[test]
fn the_row_menu_copies_a_line_and_deletes_rows() {
    let mut model = trace(120, 40);
    let at = row_rect(&model, 104);
    send(
        &mut model,
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: at.x + 2,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        }),
    );
    assert_eq!(selected(&model), (vec![104], Some(104)));
    let labels: Vec<String> = model
        .frame
        .menu
        .as_ref()
        .expect("the row's menu")
        .items
        .iter()
        .filter_map(|item| match item {
            MenuItem::Item(entry) => Some(entry.label.clone()),
            MenuItem::Separator => None,
        })
        .collect();
    assert_eq!(labels, ["Copy message", "Copy as JSON", "Delete"]);
    insta::assert_snapshot!("row_menu", shot(&mut model));
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Trace line copied")
    );
    assert_eq!(model.focus, LIST);
    // From the keyboard: the menu key's stand-in, on a flow.
    let _ = model.ui.select([102, 105], Some(105));
    let _ = shot(&mut model);
    shift(&mut model, KeyCode::F(10));
    let menu = model.frame.menu.as_ref().expect("the row's menu");
    let labels: Vec<&str> = menu
        .items
        .iter()
        .filter_map(|item| match item {
            MenuItem::Item(entry) => Some(entry.label.as_str()),
            MenuItem::Separator => None,
        })
        .collect();
    assert_eq!(labels, ["Copy URL", "Open in capture", "Delete 2 rows"]);
    key(&mut model, KeyCode::Char('G'));
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::ClearFlows(Some(ids))] if *ids == [102, 105]
    ));
}

#[test]
fn follow_selects_what_arrives() {
    let mut model = trace(120, 40);
    let follow = model
        .frame
        .hit
        .rect(Target::Status(crate::model::StatusStop::Follow))
        .unwrap();
    send(&mut model, click_at(follow.x, follow.y));
    assert!(model.ui.follow);
    assert_eq!(model.ui.focused_id, Some(108));
    model.update(Msg::Flows(vec![FlowEvent::TraceLines {
        lines: vec![line(109, TraceLevel::Warn, None, "late")],
    }]));
    assert_eq!(selected(&model), (vec![109], Some(109)));
    // A press on a row stops following.
    let _ = shot(&mut model);
    let at = row_rect(&model, 103);
    send(&mut model, click_at(at.x + 2, at.y));
    assert!(!model.ui.follow);
}

// -------------------------------------------------------------------------- the detail

#[test]
fn the_link_to_the_flow_before_opens_it_in_capture() {
    let mut model = trace(120, 40);
    let _ = model.ui.select([106], Some(106));
    let _ = shot(&mut model);
    // Tab: into the detail, past the close button, the tree and the copy buttons.
    model.focus = LIST;
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, DETAIL);
    assert_eq!(model.trace.detail_stop, DetailStop::Close);
    for stop in [
        DetailStop::Tree,
        DetailStop::CopyMessage,
        DetailStop::CopyJson,
        DetailStop::JustBefore,
    ] {
        key(&mut model, KeyCode::Tab);
        assert_eq!(model.trace.detail_stop, stop);
    }
    let out = shot(&mut model);
    assert!(out.contains("just before #105 GET ERR /pay"), "{out}");
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(model.focus, Focus::Flows);
    assert_eq!(selected(&model), (vec![105], Some(105)));

    // By a click, from a line further on.
    ctrl(&mut model, '6');
    let _ = model.ui.select([108], Some(108));
    let _ = shot(&mut model);
    let link = hit_rect(&model, &TraceHit::Detail(DetailStop::JustBefore));
    send(&mut model, click_at(link.x + 3, link.y));
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(selected(&model), (vec![107], Some(107)));
}

#[test]
fn the_tree_folds_and_the_buttons_copy() {
    let mut model = trace(120, 40);
    let _ = model.ui.select([104], Some(104));
    let _ = shot(&mut model);
    // The root, `items` and its closed item, `total`.
    assert_eq!(model.trace.tree.rows().len(), 4);
    model.focus = DETAIL;
    model.trace.detail_stop = DetailStop::Tree;
    // ↓ to `items`, ← closes it.
    while model.trace.tree.rows()[model.trace.tree.selected]
        .name
        .as_deref()
        != Some("items")
    {
        key(&mut model, KeyCode::Down);
    }
    key(&mut model, KeyCode::Left);
    assert_eq!(model.trace.tree.rows().len(), 3);
    key(&mut model, KeyCode::Tab);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Message copied")
    );
    let _ = shot(&mut model);
    let snippet = hit_rect(&model, &TraceHit::Detail(DetailStop::CopySnippet));
    send(&mut model, click_at(snippet.x + 1, snippet.y));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Snippet copied")
    );
    // A press on a button leaves the keyboard where it was.
    assert_eq!(model.focus, DETAIL);
}

#[test]
fn closing_the_details_gives_the_list_the_width_until_a_row_is_chosen() {
    let mut model = trace(120, 40);
    let _ = model.ui.select([101], Some(101));
    let _ = shot(&mut model);
    let close = hit_rect(&model, &TraceHit::Detail(DetailStop::Close));
    send(&mut model, click_at(close.x + 1, close.y));
    assert!(model.ui.detail_closed);
    assert!(!stops(&model).contains(&DETAIL));
    let _ = shot(&mut model);
    assert!(model.trace.detail_area.width == 0);
    key(&mut model, KeyCode::Down);
    assert!(!model.ui.detail_closed);
    let _ = shot(&mut model);
    assert!(model.trace.detail_area.width > 0);
}

#[test]
fn alt_verbs_reach_the_focused_flow_from_the_list() {
    let mut model = trace(120, 40);
    let _ = model.ui.select([107], Some(107));
    send(
        &mut model,
        press_with(KeyCode::Char('r'), KeyModifiers::ALT),
    );
    assert_eq!(
        model.ui.view,
        View::Rule(crate::model::ui::RuleToolView::Redirect)
    );
}

#[test]
fn a_row_focused_before_trace_opens_is_brought_into_view() {
    let mut model = test::model(120, 40);
    let lines: Vec<TraceLine> = (0..300)
        .map(|n| line(1000 + n, TraceLevel::Info, None, "tick"))
        .collect();
    model.update(Msg::Flows(vec![FlowEvent::TraceLines { lines }]));
    let _ = model.ui.select([1010], Some(1010));
    ctrl(&mut model, '6');
    let _ = shot(&mut model);
    let at = model.trace.index_of(1010).unwrap();
    assert!(model.trace.offset <= at && at < model.trace.offset + model.trace.height);
}

#[test]
fn tab_brings_the_whole_link_into_view_in_a_short_column() {
    let mut model = trace(80, 24);
    let _ = model.ui.select([106], Some(106));
    let _ = shot(&mut model);
    model.focus = LIST;
    key(&mut model, KeyCode::Tab);
    while model.trace.detail_stop != DetailStop::JustBefore {
        key(&mut model, KeyCode::Tab);
    }
    let out = shot(&mut model);
    assert!(out.contains("just before #105 GET ERR /pay"), "{out}");
    let link = hit_rect(&model, &TraceHit::Detail(DetailStop::JustBefore));
    assert!(link.y < model.trace.detail_area.bottom());
}
