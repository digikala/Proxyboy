//! `TraceDetail` of `src/features/trace/TraceDetail.tsx`: the column beside the list. The
//! focused row in full (a trace line with its data as a tree and the flow just before
//! it, or a flow in short), then how an app sends a line.

use std::ops::Range;

use gpui::{
    div, prelude::*, px, App, Context, Entity, FontWeight, HighlightStyle, InteractiveText,
    KeyDownEvent, MouseButton, Role, SharedString, StyledText, Subscription, UnderlineStyle,
    WeakEntity, Window,
};
use gpui_base::SelectableText;
use proxyboy_core::flow::FlowState;
use proxyboy_core::{FlowSummary, TraceLine};

use super::list::{copy_text, flow_code, line_tag};
use super::rows::{flow_before, line_data, sender, tool_name};
use crate::assets;
use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use crate::model::ui::{ConnectPart, Ui};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::inspector::json_tree::JsonTree;
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::card::card;
use crate::widgets::focus_ring;
use crate::widgets::icon_button::icon_button;
use crate::widgets::level_badge::level_badge;
use crate::widgets::reveal::reveal_scope;
use crate::widgets::reveal::stop;
use crate::widgets::status_color::status_color;
use crate::widgets::tag::tag;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::format::{format_clock_local, format_duration};
use proxyboy_logic::platform::THIS_MACHINE;
use proxyboy_logic::trace_addresses::{local_trace_url, TRACE_SNIPPET};
use proxyboy_logic::trace_copy::line_json;

/// `break-all`: a line may break between any two characters. gpui wraps where Unicode
/// allows a break, so a zero-width space goes between every two characters.
fn break_anywhere(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 4);
    for (index, ch) in text.chars().enumerate() {
        if index > 0 {
            out.push('\u{200b}');
        }
        out.push(ch);
    }
    out
}

/// Appends `piece` (wrapped as `break_anywhere` does, joined to what is there) and gives
/// its range in the result.
fn push_piece(out: &mut String, piece: &str) -> Range<usize> {
    if !out.is_empty() && !piece.is_empty() {
        out.push('\u{200b}');
    }
    let start = out.len();
    out.push_str(&break_anywhere(piece));
    start..out.len()
}
pub struct TraceDetail {
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    ui: Entity<Ui>,
    devices: Entity<Devices>,
    tree: Entity<JsonTree>,
    /// Whether the pointer is on the Settings link (`hover:underline`).
    settings_hover: bool,
    /// The column's scroll, which brings what the keyboard focuses into view.
    scroll: gpui::ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl TraceDetail {
    pub fn new(
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        ui: Entity<Ui>,
        devices: Entity<Devices>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _subscriptions = vec![
            cx.observe(&app, |_, _, cx| cx.notify()),
            cx.observe(&flows, |_, _, cx| cx.notify()),
            cx.observe(&ui, |_, _, cx| cx.notify()),
            cx.observe(&devices, |_, _, cx| cx.notify()),
        ];
        Self {
            app,
            flows,
            ui,
            devices,
            tree: cx.new(|_| JsonTree::fit_content()),
            settings_hover: false,
            scroll: gpui::ScrollHandle::new(),
            _subscriptions,
        }
    }

    fn sender(&self, client: &str, client_addr: &str, cx: &App) -> String {
        sender(client, client_addr, self.devices.read(cx).list.as_ref())
    }

    /// Puts the details away, so the list has the whole width; choosing a row brings
    /// them back. `-my-1 -mr-1.5 ml-auto h-6 w-6 shrink-0`
    fn close_details(&self) -> impl IntoElement {
        let ui = self.ui.clone();
        icon_button("trace-close-details", "x", px(14.), "Close the details")
            .size(px(24.))
            .ml_auto()
            .my(px(-4.))
            .mr(px(-6.))
            .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.close_detail(cx)))
    }

    fn line_detail(&self, line: &TraceLine, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let sender = self.sender(&line.client, &line.client_addr, cx);
        let before = flow_before(self.flows.read(cx), line.id).cloned();
        let data = line_data(line);
        // A line that was nothing but JSON has that JSON as its message; the tree shows
        // it better.
        let only_data = data.as_deref() == Some(line.message.as_str());
        let message = if line.message.is_empty() {
            "(empty line)".to_string()
        } else {
            line.message.clone()
        };
        match &data {
            Some(text) => self.tree.update(cx, |tree, cx| tree.set_text(text, cx)),
            None => self.tree.update(cx, |tree, cx| tree.unmount(cx)),
        }

        // `flex flex-col gap-2.5 p-4`
        card(t)
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .child(
                // `flex items-center gap-2 font-mono text-[12px]`
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .child(
                        div()
                            .text_color(t.faint)
                            .child(SharedString::from(format!("#{}", line.id))),
                    )
                    .child(level_badge(line.level, t))
                    .children(line.tag.as_deref().map(|tag| line_tag(tag, t)))
                    .child(self.close_details()),
            )
            .child(
                // `selectable break-words whitespace-pre-wrap`; nothing but data:
                // `line-clamp-3 font-mono text-[13px] font-medium break-all`, otherwise
                // `text-[18px] font-semibold`.
                div()
                    .min_w_0()
                    .map(|this| {
                        if only_data {
                            this.line_clamp(3)
                                .font_family(assets::MONO)
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                        } else {
                            this.text_size(px(18.)).font_weight(FontWeight::SEMIBOLD)
                        }
                    })
                    .child(
                        SelectableText::new("trace-line-message", message)
                            .selection_color(t.wire_bg),
                    ),
            )
            .child(
                // `selectable font-mono text-[11px] text-faint`
                div()
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(
                        SelectableText::new(
                            "trace-line-meta",
                            format!("{} · {sender}", format_clock_local(line.time)),
                        )
                        .selection_color(t.wire_bg),
                    ),
            )
            .when(data.is_some(), |this| {
                // `-mx-2 border-t border-line pt-1`; the tree is as tall as its rows and
                // the column scrolls.
                this.child(
                    div()
                        .mx(px(-8.))
                        .border_t_1()
                        .border_color(t.line)
                        .pt(px(4.))
                        .child(self.tree.clone()),
                )
            })
            .child({
                let (ui, message) = (self.ui.clone(), line.message.clone());
                let (ui2, json) = (self.ui.clone(), line_json(line));
                // `flex flex-wrap gap-1.5`
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button("trace-copy-message")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                copy_text(&ui, message.clone(), "Message", cx)
                            })
                            .child("Copy message"),
                    )
                    .child(
                        button("trace-copy-json")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .on_click(move |_, _, cx| {
                                copy_text(&ui2, json.clone(), "Trace line", cx)
                            })
                            .child("Copy as JSON"),
                    )
            })
            .when_some(before, |this, before| {
                this.child(self.just_before(&before, t))
            })
    }

    /// The link to the flow just before the line: `rounded-[5px] border border-strong
    /// px-2.5 py-2 text-left font-mono text-[12px] break-all text-fg hover:bg-hover`.
    fn just_before(&self, before: &FlowSummary, t: &Tokens) -> impl IntoElement {
        let (code, code_color, code_weight) = if before.state == FlowState::Failed {
            ("ERR".to_string(), t.err, FontWeight::SEMIBOLD)
        } else {
            let look = status_color(before.status, t);
            (
                before.status.map_or("…".to_string(), |s| s.to_string()),
                look.color,
                look.weight,
            )
        };
        // `<span className="mr-2 text-faint">just before</span>#{id} {method} <FlowCode/>
        // {path}`, `break-all`. The `mr-2` is one space of the mono face (7.2px for 8).
        let mut text = String::new();
        let lead = push_piece(&mut text, "just before ");
        push_piece(&mut text, &format!("#{} {} ", before.id, before.method));
        let code_range = push_piece(&mut text, &code);
        push_piece(&mut text, &format!(" {}", before.path));
        let highlights = vec![
            (
                lead,
                HighlightStyle {
                    color: Some(t.faint),
                    ..Default::default()
                },
            ),
            (
                code_range.clone(),
                HighlightStyle {
                    color: Some(code_color),
                    font_weight: Some(code_weight),
                    ..Default::default()
                },
            ),
        ];
        // FlowCode's `title`: a failure's reason on hover.
        let error = before
            .error
            .clone()
            .filter(|_| before.state == FlowState::Failed);
        let body = InteractiveText::new(
            "trace-just-before-text",
            StyledText::new(text).with_highlights(highlights),
        )
        .tooltip(move |index, window, cx| {
            let error = error.clone()?;
            code_range
                .contains(&index)
                .then(|| tooltip(error)(window, cx))
        });
        let (ui, id) = (self.ui.clone(), before.id);
        stop(
            div()
                .id("trace-just-before")
                .role(Role::Button)
                .focus_visible(|s| s.shadow(focus_ring(t)))
                .rounded(px(5.))
                .border_1()
                .border_color(t.strong)
                .px(px(10.))
                .py(px(8.))
                .font_family(assets::MONO)
                .text_size(px(12.))
                .text_color(t.fg)
                .hover(|s| s.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.open_flow(id, cx)))
                .tooltip(tooltip("Open this flow in capture"))
                .child(body),
        )
    }

    fn flow_detail(&self, flow: &FlowSummary, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        self.tree.update(cx, |tree, cx| tree.unmount(cx));
        let sender = self.sender(&flow.client, "", cx);
        let timing = if flow.state == FlowState::Pending {
            "pending".to_string()
        } else {
            format_duration(flow.duration_ms)
        };
        let meta = [format_clock_local(flow.started_at), timing, sender]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let error = flow
            .error
            .clone()
            .filter(|error| flow.state == FlowState::Failed && !error.is_empty());
        let (ui, id) = (self.ui.clone(), flow.id);

        card(t)
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .child(
                // `flex flex-wrap items-center gap-2 font-mono text-[12px]`
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .child(
                        div()
                            .text_color(t.faint)
                            .child(SharedString::from(format!("#{}", flow.id))),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(flow.method.clone())),
                    )
                    .child(flow_code(flow, "trace-detail-code", t))
                    .children(flow.tags.iter().map(|t| tag(tool_name(*t))))
                    .child(self.close_details()),
            )
            .child(
                // `selectable font-mono text-[14px] font-medium break-all`
                div()
                    .font_family(assets::MONO)
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        SelectableText::new("trace-flow-url", flow.url.clone())
                            .selection_color(t.wire_bg),
                    ),
            )
            .child(
                div()
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child(SelectableText::new("trace-flow-meta", meta).selection_color(t.wire_bg)),
            )
            .when_some(error, |this, error| {
                // `font-mono text-[12px] break-words text-err`
                this.child(
                    div()
                        .font_family(assets::MONO)
                        .text_size(px(12.))
                        .text_color(t.err)
                        .child(SharedString::from(error)),
                )
            })
            .child(
                div().flex().child(
                    button("trace-open-in-capture")
                        .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.open_flow(id, cx)))
                        .child("Open in capture")
                        .child(div().text_color(t.faint).child("↩")),
                ),
            )
    }

    /// `Selected`: the focused row in full.
    fn selected(&self, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let focused = self.ui.read(cx).focused_id;
        let (line, flow) = {
            let flows = self.flows.read(cx);
            (
                focused.and_then(|id| flows.trace_lines.get(&id).cloned()),
                focused.and_then(|id| flows.by_id.get(&id).cloned()),
            )
        };
        if let Some(line) = line {
            return self.line_detail(&line, t, cx);
        }
        self.tree.update(cx, |tree, cx| tree.unmount(cx));
        if let Some(flow) = flow {
            return self.flow_detail(&flow, t, cx);
        }
        // `p-4 text-[13px] text-faint`
        card(t)
            .p(px(16.))
            .text_size(px(13.))
            .text_color(t.faint)
            .child("Select a line to read it in full, with its data and the flow just before it.")
    }

    /// `SendALine`: how an app sends a line, or that the engine is not taking any.
    fn send_a_line(&self, this_view: WeakEntity<Self>, t: &Tokens, cx: &App) -> gpui::Div {
        let app = self.app.read(cx);
        let port = app
            .status
            .as_ref()
            .map_or(9090, |status| status.engine.port);
        let accepting = app
            .settings
            .as_ref()
            .is_none_or(|settings| settings.accept_trace_lines);
        let ui = self.ui.clone();
        let copy_ui = self.ui.clone();

        // `flex flex-col gap-2`
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(caption("Send a line from your app"))
            .when(!accepting, |this| {
                // `text-[12px] text-warn`, the link `text-wire hover:underline`, in the
                // run of the sentence.
                let lead =
                    "Lines from apps are dropped while “Accept trace lines from apps” is off in ";
                let link = lead.len()..lead.len() + "Settings".len();
                let text = format!("{lead}Settings.");
                let mut style = HighlightStyle {
                    color: Some(t.wire),
                    ..Default::default()
                };
                if self.settings_hover {
                    style.underline = Some(UnderlineStyle {
                        thickness: px(1.),
                        color: Some(t.wire),
                        wavy: false,
                    });
                }
                let open = move |cx: &mut App| {
                    ui.update(cx, |ui, cx| {
                        ui.open_connect(Some(ConnectPart::Settings), cx)
                    })
                };
                let (click, key) = (open.clone(), open);
                let hover = this_view.clone();
                let link_range = link.clone();
                this.child(
                    // The link is a `<button>`: the sentence takes the focus for it, and
                    // Enter or Space opens Settings.
                    stop(
                        div()
                            .id("trace-open-settings")
                            .role(Role::Link)
                            .focus_visible(|s| s.shadow(focus_ring(t)))
                            .text_size(px(12.))
                            .text_color(t.warn)
                            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                    cx.stop_propagation();
                                    key(cx);
                                }
                            })
                            .child(
                                InteractiveText::new(
                                    "trace-open-settings-text",
                                    StyledText::new(text)
                                        .with_highlights(vec![(link.clone(), style)]),
                                )
                                .on_click(vec![link], move |_, _, cx| click(cx))
                                .on_hover(
                                    move |index, _, _, cx| {
                                        let on =
                                            index.is_some_and(|index| link_range.contains(&index));
                                        let _ = hover.update(cx, |this, cx| {
                                            if this.settings_hover != on {
                                                this.settings_hover = on;
                                                cx.notify();
                                            }
                                        });
                                    },
                                ),
                            ),
                    ),
                )
            })
            .child(
                // `relative`; the snippet `selectable m-0 rounded-lg border border-line
                // bg-panel py-3 pr-10 pl-3.5 font-mono text-[12px] leading-[1.6]
                // break-words whitespace-pre-wrap text-fg`
                div()
                    .relative()
                    .child(
                        div()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(t.line)
                            .bg(t.panel)
                            .py(px(12.))
                            .pr(px(40.))
                            .pl(px(14.))
                            .font_family(assets::MONO)
                            .text_size(px(12.))
                            .line_height(gpui::relative(1.6))
                            .text_color(t.fg)
                            .child(
                                SelectableText::new("trace-snippet", TRACE_SNIPPET)
                                    .selection_color(t.wire_bg),
                            ),
                    )
                    .child(
                        // `absolute top-1.5 right-1.5 h-6 w-6`
                        icon_button("trace-copy-snippet", "copy", px(13.), "Copy the snippet")
                            .size(px(24.))
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .on_click(move |_, _, cx| {
                                copy_text(&copy_ui, TRACE_SNIPPET.to_string(), "Snippet", cx)
                            }),
                    ),
            )
            .child(
                // `text-[12px] text-pretty text-muted`, the address `selectable font-mono
                // text-fg`.
                div().text_size(px(12.)).text_color(t.muted).child({
                    let lead =
                        format!("Code on {THIS_MACHINE} that does not use the proxy posts to ");
                    let url = local_trace_url(port);
                    let tail = " instead. Plain text works too.";
                    let text = format!("{lead}{url}{tail}");
                    let range = lead.len()..lead.len() + url.len();
                    SelectableText::new("trace-local-url", text)
                        .highlights(vec![(
                            range,
                            HighlightStyle {
                                color: Some(t.fg),
                                ..Default::default()
                            },
                        )])
                        .selection_color(t.wire_bg)
                }),
            )
    }
}

impl Render for TraceDetail {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        // `aria-label="Selected line"`, `flex min-h-0 flex-col gap-4 overflow-y-auto`
        let column = div()
            .id("trace-detail")
            .debug_selector(|| "trace-detail".into())
            .track_scroll(&self.scroll)
            .role(Role::Complementary)
            .aria_label("Selected line")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(px(16.))
            .overflow_y_scroll()
            .child(self.selected(&t, cx).flex_none())
            .child(
                self.send_a_line(cx.entity().downgrade(), &t, cx)
                    .flex_none(),
            );
        reveal_scope("trace-detail-reveal", &self.scroll, column)
    }
}
