//! `TraceScreen` of `src/features/trace/TraceScreen.tsx`: the lines an app sends, between
//! the flows it makes, in the order they happened. The heading with the Show choice, the
//! filters (`filters.rs`), the list (`list.rs`) and the column beside it (`detail.rs`),
//! and the status bar with its counts.
//!
//! Mounted while Trace is shown (`window.use_keyed_state`), as React mounts it.

mod detail;
mod filters;
mod list;
mod rows;

use gpui::{
    div, prelude::*, px, App, Context, Entity, FocusHandle, FontWeight, Subscription, Window,
};

use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use crate::model::ui::{Ui, View};
use crate::theme::ActiveTokens as _;
use crate::views::status_bar::{hint, status_bar};
use crate::widgets::segmented::{segmented, SegmentedOption};

use detail::TraceDetail;
use filters::TraceFilters;
use list::TraceList;
use rows::status_counts;

/// The screen for the frame, kept while Trace is shown.
pub fn screen(
    app: &Entity<AppModel>,
    flows: &Entity<Flows>,
    ui: &Entity<Ui>,
    devices: &Entity<Devices>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TraceScreen> {
    let (app, flows, ui, devices) = (app.clone(), flows.clone(), ui.clone(), devices.clone());
    window.use_keyed_state("trace-screen", cx, move |window, cx| {
        TraceScreen::new(app, flows, ui, devices, window, cx)
    })
}

pub struct TraceScreen {
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    ui: Entity<Ui>,
    /// The screen's own focus, where the focus rests when the element that had it goes
    /// (the filter's clear button).
    focus: FocusHandle,
    filters: Entity<TraceFilters>,
    list: Entity<TraceList>,
    detail: Entity<TraceDetail>,
    _subscriptions: Vec<Subscription>,
}

impl TraceScreen {
    fn new(
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        ui: Entity<Ui>,
        devices: Entity<Devices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let filters = {
            let (ui, flows, focus) = (ui.clone(), flows.clone(), focus.clone());
            cx.new(|cx| TraceFilters::new(ui, flows, focus, window, cx))
        };
        let list = {
            let (app, flows, ui) = (app.clone(), flows.clone(), ui.clone());
            cx.new(|cx| TraceList::new(app, flows, ui, cx))
        };
        let detail = {
            let (app, flows, ui) = (app.clone(), flows.clone(), ui.clone());
            cx.new(|cx| TraceDetail::new(app, flows, ui, devices, cx))
        };
        let _subscriptions = vec![
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&flows, |_, _, cx| cx.notify()),
            cx.observe(&ui, |_, _, cx| cx.notify()),
            cx.observe(&list, |_, _, cx| cx.notify()),
        ];
        Self {
            app,
            flows,
            ui,
            focus,
            filters,
            list,
            detail,
            _subscriptions,
        }
    }
}

impl Render for TraceScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (show_requests, selected, detail_closed, focused) = {
            let ui = self.ui.read(cx);
            (
                ui.trace_filter.show_requests,
                ui.selected().len(),
                ui.detail_closed,
                ui.focused_id,
            )
        };
        let (total, has_focused) = {
            let flows = self.flows.read(cx);
            (
                flows.trace_lines.len(),
                focused.is_some_and(|id| {
                    flows.trace_lines.contains_key(&id) || flows.by_id.contains_key(&id)
                }),
            )
        };
        let shown = self.list.read(cx).shown_lines();
        // Closed details leave the column only while there is a row they would show:
        // once the rows are cleared, the column is back with how to send a line.
        let detail_shown = !(detail_closed && has_focused);
        // `w-[320px] max-[1100px]:w-[280px]`
        let detail_width = if window.viewport_size().width < px(1100.) {
            280.
        } else {
            320.
        };

        let show = {
            let ui = self.ui.clone();
            segmented(
                "trace-show",
                vec![
                    SegmentedOption::new("all", "Lines and flows"),
                    SegmentedOption::new("lines", "Lines only"),
                ],
                if show_requests { "all" } else { "lines" },
                "Show",
            )
            .on_change(move |id, _, cx| {
                let all = *id == "all";
                ui.update(cx, |ui, cx| {
                    ui.set_trace_filter(|filter| filter.show_requests = all, cx)
                })
            })
        };

        let hints = {
            let (ui, ui3) = (self.ui.clone(), self.ui.clone());
            let filters = self.filters.clone();
            vec![
                hint("⌘K", "command", move |_, cx| {
                    ui.update(cx, |ui, cx| ui.set_command_open(true, cx))
                }),
                hint("⌘F", "find", move |window, cx| {
                    filters.update(cx, |filters, cx| filters.focus_text(window, cx))
                }),
                hint("esc", "capture", move |_, cx| {
                    ui3.update(cx, |ui, cx| ui.set_view(View::Capture, cx))
                }),
            ]
        };

        div()
            .id("trace-screen")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                // `flex min-h-0 flex-1 flex-col gap-5 px-6 py-5`
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(20.))
                    .px(px(24.))
                    .py(px(20.))
                    .child(
                        // `flex flex-wrap items-center gap-3`
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Trace"),
                            )
                            .child(
                                // `min-w-0 flex-[1_1_320px] text-[13px] text-muted`
                                div()
                                    .min_w_0()
                                    .flex_grow(1.)
                                    .flex_shrink(1.)
                                    .flex_basis(px(320.))
                                    .text_size(px(13.))
                                    .text_color(t.muted)
                                    .child("What your app said it was doing, between the calls it made."),
                            )
                            .child(show),
                    )
                    .child(self.filters.clone())
                    .child(
                        // `flex min-h-0 flex-1 gap-5`
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .gap(px(20.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .child(self.list.clone()),
                            )
                            .when(detail_shown, |this| {
                                this.child(
                                    // `flex min-h-0 w-[320px] shrink-0 flex-col`
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_none()
                                        .min_h_0()
                                        .w(px(detail_width))
                                        .child(self.detail.clone()),
                                )
                            }),
                    ),
            )
            .child(
                status_bar(&self.ui, &self.app)
                    .follow()
                    .hints(hints)
                    .child(status_counts(shown, total, selected)),
            )
    }
}
