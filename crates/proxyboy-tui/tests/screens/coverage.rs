//! The snapshots the packages' own tests leave out, so that every screen and popup is
//! pinned at 80x24, 120x40 and 200x60. What is covered where is the table in PLAN.md's
//! log entry of WP20.

use crossterm::event::KeyCode;

use super::fixture::{json_flow, key, shot, started, with_flow};
use crate::model::rules::{RuleStop, Shown};
use crate::model::ui::{DetailLayout, RuleToolView, View};
use crate::model::{Focus, Model, ScreenPart, TopStop};

const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];

/// One snapshot per size, named `<name>_<w>x<h>`.
fn at_every_size(name: &str, sizes: &[(u16, u16)], mut setup: impl FnMut(u16, u16) -> Model) {
    for &(w, h) in sizes {
        let mut model = setup(w, h);
        insta::assert_snapshot!(format!("{name}_{w}x{h}"), shot(&mut model));
    }
}

/// Capture with a JSON answer in the inspector, laid out as `layout`.
fn capture_in(layout: DetailLayout, w: u16, h: u16) -> Model {
    let (mut model, mut host) = started(w, h);
    let _ = model.ui.set_detail_layout(layout);
    let id = json_flow(&host, &model);
    if layout == DetailLayout::Hidden {
        // Nothing shows a detail, so nothing asks for one.
        let _ = model.ui.select([id], Some(id));
        host.send(&mut model, crate::msg::Msg::Tick);
        host.send(&mut model, crate::msg::Msg::Tick);
        assert!(!host.asked.iter().any(|a| a == "GetFlow"));
    } else {
        with_flow(&mut model, &mut host, id);
    }
    model
}

#[test]
fn capture_with_the_inspector_below() {
    // 80x24 is `a_json_answer_at_80x24` of the inspector (under 100 columns it is below).
    at_every_size("capture_below", &SIZES[1..], |w, h| {
        capture_in(DetailLayout::Bottom, w, h)
    });
}

#[test]
fn capture_with_the_inspector_hidden() {
    at_every_size("capture_hidden", &SIZES, |w, h| {
        let model = capture_in(DetailLayout::Hidden, w, h);
        assert!(model.ui.selected().len() == 1);
        model
    });
}

#[test]
fn the_command_bar_over_capture() {
    // 120x40 is the frame's `command_bar`.
    at_every_size("command_bar", &[SIZES[0], SIZES[2]], |w, h| {
        let (mut model, mut host) = started(w, h);
        super::fixture::ctrl(&mut model, &mut host, 'k');
        assert!(model.ui.command_open);
        model
    });
}

#[test]
fn the_row_menu_of_the_flow_table() {
    // 120x40 is the flow table's `row_menu`.
    at_every_size("row_menu", &[SIZES[0], SIZES[2]], |w, h| {
        let (mut model, mut host) = started(w, h);
        model.focus = Focus::Flows;
        key(&mut model, &mut host, KeyCode::Down);
        key(&mut model, &mut host, KeyCode::Menu);
        assert_eq!(model.focus, Focus::Popup);
        assert!(model.frame.menu.is_some());
        model
    });
}

#[test]
fn the_networks_menu() {
    // 120x40 is the frame's `networks_menu`.
    at_every_size("networks_menu", &[SIZES[0], SIZES[2]], |w, h| {
        let (mut model, mut host) = started(w, h);
        model.focus = Focus::TopBar(TopStop::Networks);
        key(&mut model, &mut host, KeyCode::Enter);
        assert_eq!(model.focus, Focus::Popup);
        assert!(model.frame.menu.is_some());
        model
    });
}

#[test]
fn the_method_select_open_on_mocks() {
    at_every_size("method_select", &SIZES, |w, h| {
        let (mut model, mut host) = started(w, h);
        super::fixture::ctrl(&mut model, &mut host, '1');
        assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
        model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Method));
        key(&mut model, &mut host, KeyCode::Enter);
        match &model.rules.shown {
            Some(Shown::Mock(e)) => assert!(e.method.open),
            _ => panic!("Mocks is not shown"),
        }
        model
    });
}
