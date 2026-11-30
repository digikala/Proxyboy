//! Diff driven the way the terminal drives it: `Msg::Term` events into the model, the
//! frame drawn into a `TestBackend` (ARCHITECTURE.md D10).

use super::*;
use crate::msg::{HostRequest, HostResult, Msg};
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render, theme};
use crossterm::event::{KeyCode, KeyModifiers};
use proxyboy_core::flow::BodyData;
use proxyboy_core::FlowDetail;
use proxyboy_logic::diff_parts::ComparePart;

const BEFORE: &str = r#"{"id":"c1","items":[{"sku":"a","qty":1}],"flags":{"newCheckout":false,"legacyCoupons":true}}"#;
const AFTER: &str =
    r#"{"id":"c1","items":[{"sku":"a","qty":2},{"sku":"b"}],"flags":{"newCheckout":true}}"#;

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

fn paste(model: &mut Model, text: &str) {
    send(model, Event::Paste(text.into()));
}

/// Diff open at `width` x `height`, drawn once so the mouse has its map.
fn diff(width: u16, height: u16) -> Model {
    let mut model = test::model(width, height);
    send(
        &mut model,
        press_with(KeyCode::Char('5'), KeyModifiers::CONTROL),
    );
    assert_eq!(model.ui.view, View::Diff);
    assert_eq!(model.focus, CARD);
    let _ = shot(&mut model);
    model
}

/// Diff with the two bodies pasted, one per side.
fn compared(width: u16, height: u16) -> Model {
    let mut model = diff(width, height);
    paste(&mut model, BEFORE);
    paste(&mut model, AFTER);
    let _ = shot(&mut model);
    model
}

/// Two JSON answers captured from the cart, as flows 101 and 102.
fn add_json_flows(model: &mut Model) {
    let flows = [101, 102].map(|id| {
        let mut f = crate::model::flows::test_data::flow(id, "api.shop.test", "https", Some(200));
        f.response_content_type = Some("application/json".into());
        f.response_size = Some(120);
        f
    });
    let _ = model
        .flows
        .apply(vec![proxyboy_core::flow::FlowEvent::Upsert {
            flows: flows.to_vec(),
        }]);
}

fn current_path(model: &Model) -> String {
    let c = &model.compare;
    c.diff.as_ref().unwrap().differences[c.current].path.clone()
}

#[test]
fn diff_at_80x24() {
    let mut model = compared(80, 24);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn diff_at_120x40() {
    let mut model = compared(120, 40);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn diff_at_200x60() {
    let mut model = compared(200, 60);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn an_empty_diff_says_what_to_do() {
    let mut model = diff(120, 40);
    let out = shot(&mut model);
    assert!(out.contains("Pick a captured flow for each side, paste JSON or open a file."));
    assert!(out.contains("Pick a flow, paste JSON or open a file"));
    assert!(out.contains("nothing to compare yet"));
    assert!(out.contains("Ctrl+K command"));
    assert!(out.contains("Down next difference"));
}

#[test]
fn a_paste_fills_the_side_that_needs_text() {
    let mut model = diff(120, 40);
    paste(&mut model, BEFORE);
    assert_eq!(model.compare.left.text, BEFORE);
    assert!(model.compare.right.text.is_empty());
    let out = shot(&mut model);
    assert!(out.contains("The right side is empty: pick a flow, paste JSON or open a file."));
    assert!(out.contains("the right side is empty"));

    paste(&mut model, AFTER);
    assert_eq!(model.compare.right.text, AFTER);
    assert_eq!(model.compare.total(), 4);
    assert_eq!(
        status(&model),
        "4 differences · member order ignored · arrays lined up item by item"
    );
    let out = shot(&mut model);
    assert!(out.contains("pasted text against pasted text"));
    assert!(out.contains("[+ 1 added] [- 1 removed] [~ 2 changed]"));

    // With the focus on a side's control the paste is that side's, whole.
    model.focus = stop(DiffStop::Picker(Side::Left));
    paste(&mut model, "[1,\r\n2]");
    assert_eq!(model.compare.left.text, "[1,\n2]");
    assert_eq!(model.compare.right.text, AFTER);
    model.focus = stop(DiffStop::Clear(Side::Right));
    paste(&mut model, "{broken");
    let out = shot(&mut model);
    assert!(out.contains("The right side is not valid JSON"));
}

#[test]
fn down_and_up_step_through_the_differences_round_the_ends() {
    let mut model = compared(120, 40);
    assert_eq!(model.compare.current, 0);
    let first = current_path(&model);
    key(&mut model, KeyCode::Down);
    assert_eq!(model.compare.current, 1);
    key(&mut model, KeyCode::Char('j'));
    assert_eq!(model.compare.current, 2);
    key(&mut model, KeyCode::Char('k'));
    key(&mut model, KeyCode::Up);
    assert_eq!(current_path(&model), first);
    key(&mut model, KeyCode::Up);
    assert_eq!(model.compare.current, 3);
    key(&mut model, KeyCode::Down);
    assert_eq!(model.compare.current, 0);
    // On the list, G and g go to the last and the first.
    key(&mut model, KeyCode::Char('G'));
    assert_eq!(model.compare.current, 3);
    key(&mut model, KeyCode::Char('g'));
    assert_eq!(model.compare.current, 0);

    // The bar's buttons and the status bar's hints do the same.
    let _ = shot(&mut model);
    let next = model
        .frame
        .hit
        .rect(Target::Region(stop(DiffStop::Next)))
        .unwrap();
    send(&mut model, click_at(next.x + 1, next.y));
    assert_eq!(model.compare.current, 1);
    assert_eq!(model.focus, stop(DiffStop::Next));
    let up = model
        .frame
        .hit
        .rect(Target::Status(crate::model::StatusStop::Hint(
            Action::PreviousDifference,
        )))
        .unwrap();
    send(&mut model, click_at(up.x + 1, up.y));
    assert_eq!(model.compare.current, 0);

    // The bar shows where it is.
    let out = shot(&mut model);
    assert!(out.contains("1 of 4"));
    assert!(out.contains("[Up] [Down] [Copy path]"));
}

#[test]
fn the_arrows_do_not_step_in_a_field_or_while_the_text_areas_show() {
    let mut model = compared(120, 40);
    // In the path field the arrows are the field's.
    model.focus = stop(DiffStop::Open(Side::Left));
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.focus, stop(DiffStop::Path));
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Char('j'));
    assert_eq!(model.compare.current, 0);
    assert_eq!(model.compare.path.as_ref().unwrap().field.text(), "j");
    key(&mut model, KeyCode::Esc);

    // The text areas: ↓ scrolls the one with the focus.
    model.focus = stop(DiffStop::Editing);
    key(&mut model, KeyCode::Enter);
    assert!(model.compare.editing);
    assert_eq!(model.focus, CARD);
    let out = shot(&mut model);
    assert!(out.contains("Show differences"));
    assert!(out.contains("Valid JSON · "));
    key(&mut model, KeyCode::Down);
    assert_eq!(model.compare.current, 0);
    model.focus = stop(DiffStop::Editing);
    key(&mut model, KeyCode::Down);
    assert_eq!(model.compare.current, 0);
    key(&mut model, KeyCode::Char(' '));
    assert!(!model.compare.editing);
}

#[test]
fn esc_goes_back_one_step_at_a_time() {
    let mut model = compared(120, 40);
    // The path field: Esc closes it and gives the focus back to its button.
    model.focus = stop(DiffStop::Open(Side::Right));
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.focus, stop(DiffStop::Path));
    key(&mut model, KeyCode::Esc);
    assert!(model.compare.path.is_none());
    assert_eq!(model.focus, stop(DiffStop::Open(Side::Right)));
    assert_eq!(model.ui.view, View::Diff);

    // An open picker: Esc closes the list only.
    model.focus = stop(DiffStop::Picker(Side::Left));
    key(&mut model, KeyCode::Enter);
    assert!(model.compare.pickers[0].open);
    key(&mut model, KeyCode::Esc);
    assert!(!model.compare.pickers[0].open);
    assert_eq!(model.ui.view, View::Diff);

    // Then off the screen to capture; the sides stay for the next visit.
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Capture);
    assert_eq!(model.focus, Focus::Flows);
    assert_eq!(model.compare.total(), 4);
}

#[test]
fn copy_path_says_what_it_copied() {
    let mut model = compared(120, 40);
    let path = current_path(&model);
    model.focus = stop(DiffStop::CopyPath);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.clone()),
        Some(format!("Copied {path}"))
    );
}

#[test]
fn format_swap_clear_and_the_options() {
    let mut model = compared(120, 40);
    model.focus = stop(DiffStop::Swap);
    key(&mut model, KeyCode::Enter);
    assert_eq!(model.compare.left.text, AFTER);
    model.focus = stop(DiffStop::Format(Side::Left));
    key(&mut model, KeyCode::Enter);
    assert!(model.compare.left.text.starts_with("{\n  \"id\": \"c1\""));
    model.focus = stop(DiffStop::SortKeys);
    key(&mut model, KeyCode::Char(' '));
    assert!(model.compare.sort_keys);
    assert!(status(&model).contains("keys sorted, member order ignored"));
    model.focus = stop(DiffStop::ShowUnchanged);
    key(&mut model, KeyCode::Char(' '));
    assert!(model.compare.show_unchanged);
    model.focus = stop(DiffStop::Clear(Side::Right));
    key(&mut model, KeyCode::Enter);
    assert!(model.compare.right.text.is_empty());
    // A side that is not JSON cannot be formatted.
    model.focus = stop(DiffStop::Picker(Side::Right));
    paste(&mut model, "nope");
    model.focus = stop(DiffStop::Format(Side::Right));
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("The right side is not valid JSON")
    );
}

#[test]
fn tab_walks_the_controls_in_the_order_of_the_page() {
    let mut model = compared(120, 40);
    let mine: Vec<Focus> = crate::views::tab_order::stops(&model)
        .into_iter()
        .filter(|s| matches!(s, Focus::Screen(_)))
        .collect();
    assert_eq!(
        mine,
        vec![
            stop(DiffStop::Picker(Side::Left)),
            stop(DiffStop::Picker(Side::Right)),
            stop(DiffStop::Part),
            stop(DiffStop::Editing),
            stop(DiffStop::SortKeys),
            stop(DiffStop::ShowUnchanged),
            stop(DiffStop::Open(Side::Left)),
            stop(DiffStop::Format(Side::Left)),
            stop(DiffStop::Clear(Side::Left)),
            stop(DiffStop::Swap),
            stop(DiffStop::Open(Side::Right)),
            stop(DiffStop::Format(Side::Right)),
            stop(DiffStop::Clear(Side::Right)),
            CARD,
            stop(DiffStop::Previous),
            stop(DiffStop::Next),
            stop(DiffStop::CopyPath),
        ]
    );
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, stop(DiffStop::Previous));
}

#[test]
fn a_picked_flow_fills_its_side_when_the_host_answers() {
    let mut model = diff(120, 40);
    add_json_flows(&mut model);
    let _ = shot(&mut model);
    let _ = model.take_requests();
    // The left picker: the first flow after "Pick a flow…".
    model.focus = stop(DiffStop::Picker(Side::Left));
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Down);
    let value = model.compare.pickers[0].options[1].value.clone();
    let id: u64 = value.strip_prefix("flow:").unwrap().parse().unwrap();
    key(&mut model, KeyCode::Enter);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::GetFlow(asked)] if *asked == id
    ));
    let summary = model.flows.by_id[&id].clone();
    let detail = |body: &str| FlowDetail {
        summary: summary.clone(),
        request_headers: vec![],
        response_headers: vec![],
        request_body: None,
        response_body: Some(BodyData {
            text: Some(body.into()),
            base64: None,
            size: body.len() as u64,
            truncated: false,
        }),
        status_text: None,
        upstream_url: None,
        requested_url: None,
    };
    model.update(Msg::Host(HostResult::FlowDetail {
        id,
        detail: Some(Box::new(detail(BEFORE))),
    }));
    assert_eq!(
        model.compare.left.origin,
        SideOrigin::Flow {
            id,
            part: ComparePart::Response
        }
    );
    assert!(model.compare.left.text.starts_with("{\n"));
    let out = shot(&mut model);
    assert!(out.contains(&format!("#{id} · ANSWER")));
    assert!(out.contains(&format!("#{id}")));

    // Requests: the side asks for the other body; this flow has none.
    model.focus = stop(DiffStop::Part);
    key(&mut model, KeyCode::Right);
    assert_eq!(model.compare.part, ComparePart::Request);
    assert!(matches!(
        model.take_requests().as_slice(),
        [HostRequest::GetFlow(asked)] if *asked == id
    ));
    model.update(Msg::Host(HostResult::FlowDetail {
        id,
        detail: Some(Box::new(detail(BEFORE))),
    }));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.clone()),
        Some(format!("Flow #{id} has no request body"))
    );
}

#[test]
fn two_selected_flows_open_side_by_side() {
    let mut model = test::model(120, 40);
    add_json_flows(&mut model);
    let ids = vec![102, 101];
    let _ = model.ui.select(ids.clone(), None);
    crate::views::frame::choose_menu_item(&mut model, "tool-diff");
    assert_eq!(model.ui.view, View::Capture);
    let asked = model.take_requests();
    assert_eq!(asked.len(), 2);
    assert!(matches!(
        asked.as_slice(),
        [HostRequest::GetFlow(101), HostRequest::GetFlow(102)]
    ));
    // One answer is not enough; the second is gone.
    let detail = |id: u64, body: &str| {
        Some(Box::new(FlowDetail {
            summary: model.flows.by_id[&id].clone(),
            request_headers: vec![],
            response_headers: vec![],
            request_body: None,
            response_body: Some(BodyData {
                text: Some(body.into()),
                base64: None,
                size: body.len() as u64,
                truncated: false,
            }),
            status_text: None,
            upstream_url: None,
            requested_url: None,
        }))
    };
    let (first, second) = (detail(101, BEFORE), detail(102, AFTER));
    model.update(Msg::Host(HostResult::FlowDetail {
        id: 101,
        detail: first.clone(),
    }));
    assert_eq!(model.ui.view, View::Capture);
    model.update(Msg::Host(HostResult::FlowDetail {
        id: 102,
        detail: None,
    }));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Flow #102 is no longer captured")
    );
    assert_eq!(model.ui.view, View::Capture);

    // Both there: the older on the left, Diff opens on its differences.
    crate::views::frame::choose_menu_item(&mut model, "tool-diff");
    let _ = model.take_requests();
    for (id, detail) in [(102, second), (101, first)] {
        model.update(Msg::Host(HostResult::FlowDetail { id, detail }));
    }
    assert_eq!(model.ui.view, View::Diff);
    assert_eq!(
        model.compare.left.source,
        "Response #101 · GET https://api.shop.test/101"
    );
    assert_eq!(model.compare.total(), 4);
    let out = shot(&mut model);
    assert!(out.contains("#101 against #102"));
    assert!(out.contains("#101 #102"));
}

#[test]
fn the_path_field_completes_and_reads_the_file() {
    let dir = std::env::temp_dir().join(format!("proxyboy-wp16-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("cart-before.json"), BEFORE).unwrap();
    let mut model = diff(120, 40);
    let _ = model.take_requests();
    model.focus = stop(DiffStop::Open(Side::Left));
    key(&mut model, KeyCode::Enter);
    paste(&mut model, &format!("{}/cart-b", dir.display()));
    key(&mut model, KeyCode::Tab);
    let typed = model
        .compare
        .path
        .as_ref()
        .unwrap()
        .field
        .text()
        .to_string();
    assert!(typed.ends_with("/cart-before.json"), "{typed}");
    let out = shot(&mut model);
    assert!(out.contains("cart-before.json"));
    key(&mut model, KeyCode::Enter);
    assert!(model.compare.path.is_none());
    assert_eq!(model.focus, stop(DiffStop::Open(Side::Left)));
    let asked = model.take_requests();
    let [HostRequest::ReadTextFile(path)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    model.update(Msg::Host(HostResult::TextFile {
        path: path.clone(),
        result: Ok(BEFORE.into()),
    }));
    assert_eq!(model.compare.left.source, *path);
    assert_eq!(
        model.compare.left.origin,
        SideOrigin::File { path: path.clone() }
    );
    let out = shot(&mut model);
    assert!(out.contains("FILE · CART-BEFORE.JSON"));
    assert!(out.contains("cart-before.json against nothing yet"));
    std::fs::remove_dir_all(&dir).unwrap();

    // A file that cannot be read is the toast.
    model.diff_open_file(Side::Right, "/nowhere.json".into());
    model.update(Msg::Host(HostResult::TextFile {
        path: "/nowhere.json".into(),
        result: Err("Cannot open /nowhere.json: gone".into()),
    }));
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Cannot open /nowhere.json: gone")
    );
}

#[test]
fn a_click_on_a_row_picks_its_difference_and_the_wheel_scrolls() {
    let mut model = compared(120, 40);
    let area = model.compare.list_area;
    let last = model.compare.total() - 1;
    let row = model.compare.diff.as_ref().unwrap().differences[last].row;
    let index = model.compare.item_of_row[&row];
    let y = area.y + (index - model.compare.offset) as u16;
    send(&mut model, click_at(area.x + 10, y));
    assert_eq!(model.compare.current, last);
    assert_eq!(model.focus, CARD);
}

/// The text areas shown with the keyboard in the left one.
fn editing(width: u16, height: u16) -> Model {
    let mut model = compared(width, height);
    model.focus = stop(DiffStop::Editing);
    key(&mut model, KeyCode::Enter);
    assert!(model.compare.editing);
    assert_eq!(model.focus, CARD);
    let _ = shot(&mut model);
    model
}

fn tick(model: &mut Model) {
    model.update(Msg::Tick);
}

#[test]
fn typing_in_a_side_compares_again_after_the_pause() {
    let mut model = editing(120, 40);
    let before = model.compare.total();
    // `"qty":1` on the left becomes `"qty":2`, as on the right.
    let at_ = BEFORE.find("\"qty\":1").unwrap() + 6;
    model.compare.editors[0].jump(0, at_);
    key(&mut model, KeyCode::Delete);
    key(&mut model, KeyCode::Char('2'));
    assert!(model.compare.left.text.contains("\"qty\":2"));
    // Not yet: typing has not paused.
    assert_eq!(model.compare.total(), before);
    tick(&mut model);
    assert_eq!(model.compare.total(), before);
    tick(&mut model);
    assert_eq!(model.compare.total(), before - 1);
    // The cursor stayed where the typing left it.
    assert_eq!(model.compare.editors[0].cursor(), (0, at_ + 1));
    // Esc stays in the text area.
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, CARD);
    assert!(model.compare.editing);
}

#[test]
fn a_paste_in_a_text_area_goes_in_at_the_cursor() {
    let mut model = editing(120, 40);
    model.focus = stop(DiffStop::RightEditor);
    model.compare.editors[1].jump(0, 1);
    paste(&mut model, "\"new\":0,");
    assert!(
        model.compare.right.text.starts_with("{\"new\":0,\"id\""),
        "{}",
        model.compare.right.text
    );
    assert_eq!(model.compare.left.text, BEFORE);
}

#[test]
fn the_differences_are_marked_in_the_text_and_each_side_finds() {
    let mut model = editing(120, 40);
    let t = theme();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal
        .draw(|f| crate::views::frame::draw(f, &mut model, &t))
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    // `"legacyCoupons":true` is removed: struck through on the left.
    let found = (0..40).find_map(|y| {
        let row: String = (0..120)
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect();
        row.find("legacyCoupons")
            .map(|i| (row[..i].chars().count() as u16, y))
    });
    let (x, y) = found.expect("the left text on screen");
    assert!(buffer[(x, y)]
        .modifier
        .contains(ratatui::style::Modifier::CROSSED_OUT));
    assert_eq!(buffer[(x, y)].bg, t.err_bg);
    // Ctrl+F is the side's own find box.
    send(
        &mut model,
        press_with(KeyCode::Char('f'), KeyModifiers::CONTROL),
    );
    assert!(model.compare.editors[0].find_open());
    assert!(!model.compare.editors[1].find_open());
    for ch in "qty".chars() {
        key(&mut model, KeyCode::Char(ch));
    }
    assert_eq!(model.compare.editors[0].match_count(), 1);
    assert_eq!(
        model.compare.left.text, BEFORE,
        "typed into the box, not the text"
    );
    assert!(shot(&mut model).contains("1/1 ▲ ▾ ✗"));
}

#[test]
fn the_status_bar_says_what_sort_keys_does_while_it_has_the_focus() {
    let mut model = compared(200, 60);
    assert_eq!(hint(&model), None);
    model.focus = stop(DiffStop::SortKeys);
    let text = "Lay out object members alphabetically. Member order never counts as a difference.";
    assert_eq!(hint(&model).as_deref(), Some(text));
    assert_eq!(
        crate::views::status_bar::focus_hint(&model).as_deref(),
        Some(text)
    );
    assert!(shot(&mut model).contains("Lay out object members alphabetically."));
}
