//! The window's Tab order, view by view, from `crates/proxyboy-app/src/views/tab_order.rs`
//! (whose tests walk the app's cycle): the top bar's stops, then on capture the live
//! rules, the find row while it is open, the sources and the line after them, the flow
//! table (its column headers and edges, then the grid), the inspector's line and the
//! inspector, and the status bar's stops; on a tool's view its parts stand between the
//! bars. gpui orders stops by the order they are painted in; here the bars are laid out
//! without drawing (`top_bar::layout`, `status_bar::layout`) so the order is known from
//! the model alone.
//!
//! Also the parts of the Esc chain (ARCHITECTURE.md D5) that are about the focus: what
//! counts as typing, and where the focus goes when it leaves a field or its region goes.

use crate::model::compare::DiffStop;
use crate::model::ui::View;
use crate::model::{Focus, Model, ScreenPart, Split};
use crate::views::{frame, status_bar, top_bar};

/// Whether the focus is in a text field, where letters are typed and Esc first leaves the
/// field (App.tsx `isTyping`). The screens with fields of their own (WP11 on) say so
/// here as they land.
pub fn typing(model: &Model) -> bool {
    // In the find row only its text and its selects are fields.
    if model.focus == Focus::Find {
        return crate::views::find_row::typing(model);
    }
    // In the inspector only a pane's find field is one (WP8).
    if matches!(model.focus, Focus::Inspector(_)) {
        return crate::views::inspector::typing(model);
    }
    // In Trace's filters only the text is one (WP17).
    if model.focus == Focus::Screen(ScreenPart::TraceFilters) {
        return crate::screens::trace::typing(model);
    }
    // Connect's fields and its open theme list (WP18).
    if crate::screens::connect::typing(model) {
        return true;
    }
    // A rule screen's fields, and its title while it is a field (WP11).
    if crate::screens::rules::typing(model) {
        return true;
    }
    matches!(
        model.focus,
        Focus::CommandBar
            | Focus::SourcesFilter
            | Focus::Screen(ScreenPart::DiffStop(DiffStop::Path))
    )
}

/// Where the keyboard rests on each view when nothing else has it: the list of what the
/// view shows (the app's window root, from which the arrows reach the list).
pub fn home(view: View) -> Focus {
    match view {
        View::Capture => Focus::Flows,
        View::Trace => Focus::Screen(ScreenPart::TraceList),
        View::Diff => Focus::Screen(ScreenPart::Diff),
        View::Connect => Focus::Screen(ScreenPart::Connect(crate::model::ui::ConnectPart::Mac)),
        View::Rule(_) => Focus::Screen(ScreenPart::RuleList),
    }
}

/// Every stop of the window now, in Tab order.
pub fn stops(model: &Model) -> Vec<Focus> {
    let mut stops: Vec<Focus> = top_bar::stops(model)
        .into_iter()
        .map(Focus::TopBar)
        .collect();
    match model.ui.view {
        View::Capture => capture_stops(model, &mut stops),
        View::Diff => stops.extend(crate::screens::diff::stops(model)),
        View::Trace => stops.extend(crate::screens::trace::stops(model)),
        View::Connect => stops.extend(crate::screens::connect::stops(model)),
        View::Rule(_) => stops.extend(crate::screens::rules::stops(model)),
    }
    stops.extend(status_bar::stops(model).into_iter().map(Focus::StatusBar));
    stops
}

/// Capture's stops between the bars.
fn capture_stops(model: &Model, stops: &mut Vec<Focus>) {
    stops.push(Focus::LiveRules);
    if crate::views::find_row::shown(&model.ui) {
        stops.push(Focus::Find);
    }
    let layout = frame::capture_layout(model, model.size.0);
    if layout.sources {
        stops.push(Focus::Sources);
        stops.push(Focus::SourcesFilter);
        stops.push(Focus::Splitter(Split::Sources));
    }
    // The table's header first: each column's button, then its edge (FlowTable's
    // `header`, painted before the grid).
    stops.extend(crate::views::flow_table::header_stops(model));
    stops.push(Focus::Flows);
    if layout.inspector.is_some() {
        stops.push(Focus::Splitter(Split::Inspector));
        stops.extend(crate::views::inspector::stops(model));
    }
}

/// One stop on (or back), wrapping. From a focus that is no stop (the command bar's, a
/// menu's) nothing moves: those own Tab.
pub fn step(model: &mut Model, forward: bool) {
    let stops = stops(model);
    if stops.is_empty() {
        return;
    }
    let at = stops.iter().position(|stop| *stop == model.focus);
    let next = match at {
        Some(at) if forward => (at + 1) % stops.len(),
        Some(at) => (at + stops.len() - 1) % stops.len(),
        // From where Tab has no place (a region that just went), the first or last.
        None if forward => 0,
        None => stops.len() - 1,
    };
    model.focus = stops[next];
    crate::views::find_row::entered(model, forward);
    crate::views::live_rules::entered(model, forward);
    crate::views::inspector::entered(model, forward);
    crate::screens::trace::entered(model, forward);
    model.dirty = true;
}

/// After every event: a focus whose stop went away (a view left, the find row closed,
/// the sources hidden) goes to the view's resting place, as the app's
/// `refocus_when_gone` gives it to the window. The command bar and a menu keep theirs.
pub fn settle(model: &mut Model) {
    if matches!(model.focus, Focus::CommandBar | Focus::Popup) {
        return;
    }
    if !stops(model).contains(&model.focus) {
        model.focus = home(model.ui.view);
        model.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Action;
    use crate::model::table::ColumnKey;
    use crate::model::ui::{DetailLayout, RuleToolView};
    use crate::model::{StatusStop, TopStop};
    use crate::views::test;

    fn names(stops: &[Focus]) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for stop in stops {
            let part = match stop {
                Focus::TopBar(_) => "top-bar".to_string(),
                Focus::StatusBar(_) => "status-bar".to_string(),
                Focus::Splitter(_) => "|".to_string(),
                Focus::Inspector(_) => "inspector".to_string(),
                // The filter field is inside the column, as in the app.
                Focus::SourcesFilter => "Sources".to_string(),
                // The header's buttons and edges are the table's, as in the app.
                Focus::FlowHeader(_) | Focus::FlowEdge(_) => "Flows".to_string(),
                other => format!("{other:?}"),
            };
            if seen.last() != Some(&part) {
                seen.push(part);
            }
        }
        seen
    }

    #[test]
    fn capture_tabs_through_the_window_in_the_order_of_the_page() {
        let model = test::model(200, 60);
        assert_eq!(
            names(&stops(&model)),
            [
                "top-bar",
                "LiveRules",
                "Sources",
                "|",
                "Flows",
                "|",
                "inspector",
                "status-bar"
            ]
        );
        // The top bar's stops in the app's order.
        let top: Vec<Focus> = stops(&model)
            .into_iter()
            .filter(|s| matches!(s, Focus::TopBar(_)))
            .collect();
        assert_eq!(
            top,
            [
                TopStop::Sources,
                TopStop::Command,
                TopStop::Pair,
                TopStop::Ip,
                TopStop::Port,
                TopStop::Networks,
                TopStop::Capturing,
                TopStop::Clear
            ]
            .map(Focus::TopBar)
        );
        let status: Vec<Focus> = stops(&model)
            .into_iter()
            .filter(|s| matches!(s, Focus::StatusBar(_)))
            .collect();
        assert_eq!(
            status,
            [
                StatusStop::Follow,
                StatusStop::Hint(Action::ToggleCommandBar),
                StatusStop::Hint(Action::Find),
                StatusStop::Hint(Action::TogglePause),
                StatusStop::Hint(Action::ClearFlows),
            ]
            .map(Focus::StatusBar)
        );
    }

    #[test]
    fn the_find_row_comes_after_the_live_rules_and_the_sources_can_go() {
        let mut model = test::model(200, 60);
        let _ = model.ui.set_find_open(true);
        let _ = model.ui.set_detail_layout(DetailLayout::Bottom);
        let _ = model.ui.toggle_sources();
        assert_eq!(
            names(&stops(&model)),
            [
                "top-bar",
                "LiveRules",
                "Find",
                "Flows",
                "|",
                "inspector",
                "status-bar"
            ]
        );
        let _ = model.ui.set_detail_layout(DetailLayout::Hidden);
        assert_eq!(
            names(&stops(&model)),
            ["top-bar", "LiveRules", "Find", "Flows", "status-bar"]
        );
    }

    #[test]
    fn every_column_header_and_edge_is_a_stop_before_the_grid() {
        // Under 140 columns the optional columns are not shown, so not stops.
        let model = test::model(120, 40);
        let all = stops(&model);
        let at = all.iter().position(|s| *s == Focus::Flows).unwrap();
        let header: Vec<Focus> = all[..at]
            .iter()
            .copied()
            .filter(|s| matches!(s, Focus::FlowHeader(_) | Focus::FlowEdge(_)))
            .collect();
        let keys = [
            ColumnKey::Id,
            ColumnKey::Method,
            ColumnKey::Status,
            ColumnKey::Host,
            ColumnKey::Path,
            ColumnKey::Rule,
            ColumnKey::Type,
            ColumnKey::ResponseSize,
            ColumnKey::DurationMs,
        ];
        let expected: Vec<Focus> = keys
            .iter()
            .flat_map(|k| [Focus::FlowHeader(*k), Focus::FlowEdge(*k)])
            .collect();
        assert_eq!(header, expected);
        // They come right before the grid.
        assert_eq!(all[at - 1], Focus::FlowEdge(ColumnKey::DurationMs));
    }

    #[test]
    fn under_100_columns_the_sources_are_not_a_stop() {
        let model = test::model(80, 24);
        let all = stops(&model);
        assert!(!all.contains(&Focus::Sources));
        assert!(!all.contains(&Focus::TopBar(TopStop::Sources)));
        assert!(all.contains(&Focus::Splitter(Split::Inspector)));
    }

    #[test]
    fn the_screens_tab_through_their_parts_between_the_bars() {
        let mut model = test::model(120, 40);
        let _ = model.ui.set_view(View::Trace);
        assert_eq!(
            names(&stops(&model)),
            [
                "top-bar",
                "Screen(TraceFilters)",
                "Screen(TraceList)",
                "Screen(TraceDetail)",
                "status-bar"
            ]
        );
        // A rule screen before its editor is made: the list's header and rows, and New
        // of the empty screen (WP11; `screens::rules::stops`).
        let _ = model.ui.set_view(View::Rule(RuleToolView::Script));
        assert_eq!(
            names(&stops(&model)),
            [
                "top-bar",
                "Screen(Rule(ToolSwitch))",
                "Screen(Rule(New))",
                "Screen(RuleList)",
                "Screen(Rule(EmptyNew))",
                "status-bar"
            ]
        );
        // Elsewhere the top bar has the `capture` link instead of pair, pause and clear.
        let top: Vec<Focus> = stops(&model)
            .into_iter()
            .filter(|s| matches!(s, Focus::TopBar(_)))
            .collect();
        assert_eq!(
            top,
            [
                TopStop::Command,
                TopStop::Capture,
                TopStop::Ip,
                TopStop::Port,
                TopStop::Networks
            ]
            .map(Focus::TopBar)
        );
    }

    #[test]
    fn tab_wraps_both_ways_and_a_gone_stop_settles_home() {
        let mut model = test::model(200, 60);
        let all = stops(&model);
        model.focus = *all.last().unwrap();
        step(&mut model, true);
        assert_eq!(model.focus, all[0]);
        step(&mut model, false);
        assert_eq!(model.focus, *all.last().unwrap());

        model.focus = Focus::Sources;
        let _ = model.ui.toggle_sources();
        settle(&mut model);
        assert_eq!(model.focus, Focus::Flows);
        let _ = model.ui.set_view(View::Diff);
        settle(&mut model);
        assert_eq!(model.focus, Focus::Screen(ScreenPart::Diff));
    }
}
