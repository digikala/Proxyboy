//! The window's Tab order, view by view, against the order of the focusable elements in
//! the React app's DOM (`src/App.tsx` and the screens, at 6e0a788), which is what Tab
//! followed there. gpui orders tab stops by the order they are painted in; these tests
//! walk the whole cycle with Tab in a window laid out as main.rs opens it (under
//! gpui-component's `Root`, which binds Tab), and name each stop by the part of the
//! window it is in.

use gpui::{prelude::*, Bounds, Entity, FocusHandle, Pixels, TestAppContext, VisualTestContext};

use crate::model::ui::{DetailLayout, RuleToolView, Ui, View};
use crate::model::{app::AppModel, devices::Devices, flows::Flows};
use crate::views::frame::Frame;
use crate::widgets::reveal::{focused_bounds, take_painted};
use reroute_logic::mock_traffic::{default_rules, Mock, MockOptions};

/// A whole window with the mock's flows, one with a JSON answer selected.
fn window(cx: &mut TestAppContext) -> (Entity<Ui>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::theme::apply(
            crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
            cx,
        );
        let bindings = crate::actions::bindings(cx);
        cx.bind_keys(bindings);
    });
    let mock = Mock::new(
        MockOptions {
            seed: 20,
            quiet: true,
            ..MockOptions::default()
        },
        1_700_000_000_000,
    );
    let events = mock
        .events()
        .try_recv()
        .expect("the mock replays its flows");
    let json = (1..100)
        .find(|id| {
            mock.get_flow(*id).is_some_and(|flow| {
                flow.response_headers.iter().any(|header| {
                    header.name.eq_ignore_ascii_case("content-type")
                        && header.value.contains("json")
                })
            })
        })
        .expect("the mock answers some flows with JSON");
    let mock = std::sync::Arc::new(mock);
    cx.update(|cx| cx.set_global(crate::bridge::test_host(mock)));
    let app = cx.new(|_| AppModel {
        rules: Some(default_rules()),
        ..AppModel::default()
    });
    let flows = cx.new(|_| Flows::default());
    flows.update(cx, |flows, _| flows.apply(events));
    let ui = cx.new(Ui::new);
    ui.update(cx, |ui, cx| ui.select(vec![json], Some(json), cx));
    let devices = cx.new(|_| Devices::default());
    let menu_bar = cx.update(|cx| crate::menu::MenuBar::start(ui.clone(), app.clone(), cx));
    let frame_ui = ui.clone();
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let frame = cx.new(|cx| Frame::new(app, flows, frame_ui, devices, menu_bar, window, cx));
        gpui_component::Root::new(frame, window, cx)
    });
    // Focus and blur are only heard in an active window.
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1440.), gpui::px(900.)));
    settle(cx);
    (ui, cx)
}

/// Tests have no frame loop: the frames a view change waits for.
fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
}

fn show(ui: &Entity<Ui>, view: View, cx: &mut VisualTestContext) {
    ui.update(cx, |ui, cx| ui.set_view(view, cx));
    settle(cx);
}

/// One stop: its handle and where it was laid out.
type Stop = (FocusHandle, Bounds<Pixels>);

/// Tab, from wherever the focus is, until a stop comes round again: the whole cycle,
/// starting at the window's first stop (the top bar's first).
fn cycle(cx: &mut VisualTestContext) -> Vec<Stop> {
    // One frame: no two elements share a focus handle (`stop` keeps one per element id),
    // which would make Tab skip or loop.
    take_painted();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let painted = take_painted();
    assert!(!painted.is_empty(), "the frame was drawn");
    for (at, handle) in painted.iter().enumerate() {
        assert!(
            !painted[..at].contains(handle),
            "two elements share the focus handle {handle:?}"
        );
    }
    let mut stops: Vec<Stop> = Vec::new();
    for _ in 0..300 {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        let stop = cx.update(|window, cx| {
            let focused = window.focused(cx).expect("Tab leaves the focus somewhere");
            let bounds = focused_bounds(window, cx).unwrap_or_else(|| {
                panic!(
                    "a stop that does not record its bounds (widgets::reveal), after {:?}",
                    stops.last().map(|(_, bounds)| bounds)
                )
            });
            (focused, bounds)
        });
        if let Some(at) = stops.iter().position(|(focus, _)| *focus == stop.0) {
            let mut cycle = stops.split_off(at);
            // Start at the top bar's first stop: one in the bar after one that is not.
            let in_bar = |stop: &Stop| stop.1.top() < gpui::px(49.);
            let first = (0..cycle.len())
                .find(|at| {
                    in_bar(&cycle[*at]) && !in_bar(&cycle[(at + cycle.len() - 1) % cycle.len()])
                })
                .unwrap_or(0);
            cycle.rotate_left(first);
            return cycle;
        }
        stops.push(stop);
    }
    panic!("Tab never came round");
}

/// The part of the window each stop is in, by the debug selectors of the parts, in the
/// order Tab reaches them; `|` is a splitter's line between two parts, `-` the rest.
fn parts(cx: &mut VisualTestContext, stops: &[Stop], names: &[&'static str]) -> Vec<&'static str> {
    let regions: Vec<(&'static str, Bounds<Pixels>)> = names
        .iter()
        .filter_map(|name| cx.debug_bounds(name).map(|bounds| (*name, bounds)))
        .collect();
    let mut seen: Vec<&'static str> = Vec::new();
    for (_, bounds) in stops {
        let center = bounds.center();
        let part = regions
            .iter()
            .find(|(_, region)| region.contains(&center))
            .map_or_else(
                || {
                    if bounds.size.width <= gpui::px(1.) || bounds.size.height <= gpui::px(1.) {
                        "|"
                    } else {
                        "-"
                    }
                },
                |(name, _)| *name,
            );
        if seen.last() != Some(&part) {
            seen.push(part);
        }
    }
    seen
}

const CAPTURE: &[&str] = &[
    "top-bar",
    "live-rules",
    "find-row",
    "sources",
    "flow-table",
    "inspector",
    "status-bar",
];

/// Where in the cycle the element of `selector` is a stop.
fn is_at(cx: &mut VisualTestContext, stops: &[Stop], selector: &'static str) -> Vec<usize> {
    let Some(target) = cx.debug_bounds(selector) else {
        return Vec::new();
    };
    stops
        .iter()
        .enumerate()
        .filter(|(_, (_, bounds))| *bounds == target)
        .map(|(at, _)| at)
        .collect()
}

#[gpui::test]
fn capture_tabs_through_the_window_in_the_order_of_the_page(cx: &mut TestAppContext) {
    let (_, cx) = window(cx);
    let stops = cycle(cx);
    // App.tsx: TopBar, LiveRules, FindRow (closed), the sources' Splitter (Sources, its
    // separator, then the table's Splitter: FlowTable, separator, Inspector), StatusBar.
    assert_eq!(
        parts(cx, &stops, CAPTURE),
        [
            "top-bar",
            "live-rules",
            "sources",
            "|",
            "flow-table",
            "|",
            "inspector",
            "status-bar"
        ]
    );
    // The inspector's tab rows are stops, one per row: the chosen tab (`tabIndex={on ?
    // 0 : -1}`), the others by the arrows.
    assert_eq!(is_at(cx, &stops, "tab-Response").len(), 1);
    assert!(is_at(cx, &stops, "tab-Summary").is_empty());
    assert!(is_at(cx, &stops, "tab-Request").is_empty());
}

#[gpui::test]
fn the_inspector_below_the_table_and_the_sources_hidden(cx: &mut TestAppContext) {
    let (ui, cx) = window(cx);
    ui.update(cx, |ui, cx| ui.set_detail_layout(DetailLayout::Bottom, cx));
    settle(cx);
    let stops = cycle(cx);
    assert_eq!(
        parts(cx, &stops, CAPTURE),
        [
            "top-bar",
            "live-rules",
            "sources",
            "|",
            "flow-table",
            "|",
            "inspector",
            "status-bar"
        ]
    );
    assert_eq!(is_at(cx, &stops, "tab-Response").len(), 1);

    ui.update(cx, |ui, cx| ui.toggle_sources(cx));
    settle(cx);
    let stops = cycle(cx);
    assert_eq!(
        parts(cx, &stops, CAPTURE),
        [
            "top-bar",
            "live-rules",
            "flow-table",
            "|",
            "inspector",
            "status-bar"
        ]
    );
}

#[gpui::test]
fn the_find_row_comes_after_the_live_rules(cx: &mut TestAppContext) {
    let (ui, cx) = window(cx);
    ui.update(cx, |ui, cx| ui.set_find_open(true, cx));
    settle(cx);
    let stops = cycle(cx);
    assert_eq!(
        parts(cx, &stops, CAPTURE),
        [
            "top-bar",
            "live-rules",
            "find-row",
            "sources",
            "|",
            "flow-table",
            "|",
            "inspector",
            "status-bar"
        ]
    );
}

#[gpui::test]
fn trace_tabs_from_the_filters_through_the_list_to_the_details(cx: &mut TestAppContext) {
    let (ui, cx) = window(cx);
    show(&ui, View::Trace, cx);
    let stops = cycle(cx);
    // TraceScreen.tsx: the heading's Segmented and TraceFilters, TraceList, TraceDetail,
    // StatusBar.
    assert_eq!(
        parts(
            cx,
            &stops,
            &["top-bar", "trace-list", "trace-detail", "status-bar"]
        ),
        ["top-bar", "-", "trace-list", "trace-detail", "status-bar"]
    );
}

#[gpui::test]
fn diff_and_connect_tab_through_their_column_between_the_bars(cx: &mut TestAppContext) {
    let (ui, cx) = window(cx);
    show(&ui, View::Diff, cx);
    let stops = cycle(cx);
    assert_eq!(
        parts(cx, &stops, &["top-bar", "diff-main", "status-bar"]),
        ["top-bar", "diff-main", "status-bar"]
    );

    show(&ui, View::Connect, cx);
    let stops = cycle(cx);
    assert_eq!(
        parts(cx, &stops, &["top-bar", "connect-main", "status-bar"]),
        ["top-bar", "connect-main", "status-bar"]
    );
    // The cards one after the other (cards.tsx), across the grid's columns.
    let main = cx.debug_bounds("connect-main").expect("Connect is shown");
    let width = f32::from(main.size.width) / 4.;
    let columns: Vec<f32> = stops
        .iter()
        .filter(|(_, bounds)| main.contains(&bounds.center()))
        .map(|(_, bounds)| (f32::from(bounds.left() - main.left()) / width).floor())
        .collect();
    assert!(
        columns.windows(2).all(|pair| pair[0] <= pair[1]),
        "{columns:?}"
    );
}

#[gpui::test]
fn the_rule_screens_tab_from_the_list_through_the_editor_to_the_rail(cx: &mut TestAppContext) {
    let (ui, cx) = window(cx);
    // RuleScreen.tsx: RuleList, then `main` (UnsavedBar, the heading with its buttons,
    // the editor's fields, the rail), StatusBar.
    let names = &[
        "top-bar",
        "rule-list",
        "rule-rail",
        "rule-main",
        "status-bar",
    ];
    for (tool, rail) in [
        (RuleToolView::Mock, true),
        (RuleToolView::Redirect, true),
        // Scripting's rail has the toggle between the reference and the store.
        (RuleToolView::Script, true),
        (RuleToolView::Expose, true),
    ] {
        show(&ui, View::Rule(tool), cx);
        let stops = cycle(cx);
        let mut expected = vec!["top-bar", "rule-list", "rule-main"];
        if rail {
            expected.push("rule-rail");
        }
        expected.push("status-bar");
        assert_eq!(parts(cx, &stops, names), expected, "{tool:?}");
        // The heading's buttons come before the fields below them.
        let main = cx.debug_bounds("rule-main").expect("the editor is shown");
        let tops: Vec<Pixels> = stops
            .iter()
            .filter(|(_, bounds)| main.contains(&bounds.center()))
            .map(|(_, bounds)| bounds.top())
            .collect();
        assert!(tops.len() > 3, "{tool:?}");
        assert!(
            tops[..3].iter().all(|top| *top < tops[3]),
            "{tool:?} {tops:?}"
        );
    }
}

// ------------------------------------------------------------ scrolled into view

/// The redirect screen at the window's smallest size, where its column is taller than
/// the window, and the stops of that column (found where it all fits).
fn small_redirect(
    cx: &mut TestAppContext,
) -> (Vec<FocusHandle>, Bounds<Pixels>, &mut VisualTestContext) {
    let (ui, cx) = window(cx);
    show(&ui, View::Rule(RuleToolView::Redirect), cx);
    cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(2000.)));
    settle(cx);
    let stops = cycle(cx);
    let tall = cx.debug_bounds("rule-main").expect("the editor is shown");
    let column_stops = stops
        .into_iter()
        .filter(|(_, bounds)| tall.contains(&bounds.center()))
        .map(|(focus, _)| focus)
        .collect();
    // Back to the top bar, so the walk starts above the column.
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(560.)));
    settle(cx);
    let column = cx.debug_bounds("rule-main").expect("the editor is shown");
    (column_stops, column, cx)
}

fn in_view(stop: &Bounds<Pixels>, column: &Bounds<Pixels>) -> bool {
    stop.top() >= column.top() && stop.bottom() <= column.bottom()
}

/// The focused stop's bounds, when it is one of `stops`.
fn focused_among(cx: &mut VisualTestContext, stops: &[FocusHandle]) -> Option<Bounds<Pixels>> {
    cx.update(|window, cx| {
        let focused = window.focused(cx)?;
        stops
            .contains(&focused)
            .then(|| focused_bounds(window, cx))?
    })
}

#[gpui::test]
fn a_field_tabbed_to_below_the_fold_is_scrolled_into_view(cx: &mut TestAppContext) {
    let (stops, column, cx) = small_redirect(cx);
    assert!(stops.len() > 10);
    let mut reached = 0;
    for _ in 0..80 {
        cx.simulate_keystrokes("tab");
        settle(cx);
        if let Some(bounds) = focused_among(cx, &stops) {
            assert!(in_view(&bounds, &column), "{bounds:?} not in {column:?}");
            reached += 1;
        }
    }
    assert!(reached >= stops.len());
    // The last of them was far below the window: the column scrolled.
    assert!(cx
        .debug_bounds("rule-title")
        .is_some_and(|title| title.top() < column.top()));

    // Shift-Tab back up scrolls only as far as it takes.
    for _ in 0..80 {
        cx.simulate_keystrokes("shift-tab");
        settle(cx);
        if let Some(bounds) = focused_among(cx, &stops) {
            assert!(in_view(&bounds, &column), "{bounds:?} not in {column:?}");
        }
    }
}

#[gpui::test]
fn the_column_does_not_move_for_the_mouse_or_for_a_focus_that_stays(cx: &mut TestAppContext) {
    let (_, column, cx) = small_redirect(cx);
    // Tab down to a stop the column had to scroll to.
    let mut field = None;
    for _ in 0..60 {
        cx.simulate_keystrokes("tab");
        settle(cx);
        let title_gone = cx
            .debug_bounds("rule-title")
            .is_none_or(|title| title.bottom() < column.top());
        let focused = cx.update(|window, cx| window.focused(cx));
        if title_gone {
            field = focused;
            break;
        }
    }
    let field = field.expect("a stop far down the column");
    // The wheel takes the column back to the top while the stop keeps the focus: it
    // stays where the wheel left it.
    cx.simulate_event(gpui::ScrollEvent {
        position: column.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(5000.))),
        ..Default::default()
    });
    settle(cx);
    let title = cx.debug_bounds("rule-title").expect("the heading");
    assert!(title.top() >= column.top(), "the wheel's scroll was undone");
    assert!(cx.update(|window, _| field.is_focused(window)));

    // A click focuses what is in view; focus moved by code right after it does not
    // scroll either (a browser would, but nothing here moves the focus off-screen
    // after a click).
    cx.simulate_click(column.center(), gpui::Modifiers::default());
    settle(cx);
    cx.update(|window, cx| window.focus(&field, cx));
    settle(cx);
    let title = cx.debug_bounds("rule-title").expect("the heading");
    assert!(title.top() >= column.top(), "moved for the mouse");
}
