//! `TopBar` of `src/components/TopBar.tsx`: the mark, the sources toggle, the command
//! field in the middle, and on the right the listening chip (`Address`) with, on capture,
//! pair, pause/resume and clear, or on any other view the `capture` link back.
//!
//! The bar moves the window the way gpui-component's `TitleBar` does: a press that no
//! control took (`prevent_default`) and then a move with the button held starts a window
//! move; a double click zooms. The right-hand group is not a drag region in the TSX, so
//! it takes its presses too.

use gpui::accesskit::HasPopup;
use gpui::{
    div, img, prelude::*, px, App, Bounds, Context, Element, ElementId, Entity, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseButton, MouseMoveEvent, Pixels, Role,
    SharedString, Subscription, Window,
};
use gpui_base::ElementExt as _;
use gpui_component::InteractiveElementExt as _;

use proxyboy_core::TraceLevel;

use crate::assets;
use crate::bridge;
use crate::model::app::AppModel;
use crate::model::ui::{PairRequest, RuleToolView, ToolTarget, Ui, View};
use crate::screens::diff::model::{summary as diff_summary, Compare};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::context_menu::{ContextMenu, MenuEntry, MenuItem};
use crate::widgets::kbd::kbd;
use crate::widgets::reveal::stop;
use crate::widgets::tag::{tag, TagSize};
use crate::widgets::tooltip::tooltip;
use crate::widgets::{focus_ring, icon};
use proxyboy_logic::networks::network_name;
use proxyboy_logic::platform::{keys, IS_WINDOWS, THIS_MACHINE, THIS_MACHINE_TITLE};
use proxyboy_logic::tools::{rule_of, rule_summary, RuleTool};

/// TopBar.tsx: `h-[49px]`.
pub const TOP_BAR_HEIGHT: Pixels = px(49.);
/// TopBar.tsx: `pl-[84px]`, the room macOS draws the traffic lights in.
const TRAFFIC_LIGHTS_WIDTH: Pixels = px(84.);

/// What is open, in a line, for the command field of a view other than capture
/// (`useSummary`). `compare` is Diff's store, when it has been made.
fn summary(view: View, ui: &Ui, app: &AppModel, compare: Option<&Compare>) -> String {
    match view {
        View::Rule(tool) => {
            let rules = app.rules.as_ref();
            let selected = ui.tool_selection.get(&tool).map(String::as_str);
            if let Some(found) = rule_of(rules, rule_tool(tool), selected) {
                return rule_summary(found);
            }
            let count = rules.map_or(0, |rules| match tool {
                RuleToolView::Mock => rules.mocks.len(),
                RuleToolView::Redirect => rules.redirects.len(),
                RuleToolView::Script => rules.scripts.len(),
                RuleToolView::Expose => rules.exposed_ports.len(),
            });
            let noun = match tool {
                RuleToolView::Expose => "exposed port",
                other => other.name(),
            };
            match count {
                0 => format!("no {noun} yet"),
                1 => format!("1 {noun}"),
                n => format!("{n} {noun}s"),
            }
        }
        // A side loaded from a flow says so as "Response #12 · GET https://…".
        View::Diff => compare.map_or_else(
            || diff_summary("", ""),
            |compare| diff_summary(&compare.left.source, &compare.right.source),
        ),
        View::Connect => if IS_WINDOWS {
            "pc · android · ios · agents"
        } else {
            "mac · android · ios · agents"
        }
        .to_string(),
        View::Capture | View::Trace => {
            let filter = &ui.trace_filter;
            let text = filter.text.trim();
            let mut parts: Vec<String> = Vec::new();
            if !text.is_empty() {
                parts.push(format!("\"{text}\""));
            }
            parts.push(if filter.tags.is_empty() {
                "all tags".to_string()
            } else {
                filter.tags.join(" ")
            });
            if !filter.levels.is_empty() {
                let levels: Vec<&str> = filter.levels.iter().map(|l| level_name(*l)).collect();
                parts.push(levels.join(" "));
            }
            parts.push(
                if filter.show_requests {
                    "lines and flows"
                } else {
                    "lines only"
                }
                .to_string(),
            );
            parts.join(" · ")
        }
    }
}

fn level_name(level: TraceLevel) -> &'static str {
    match level {
        TraceLevel::Debug => "debug",
        TraceLevel::Info => "info",
        TraceLevel::Warn => "warn",
        TraceLevel::Error => "error",
    }
}

fn rule_tool(tool: RuleToolView) -> RuleTool {
    match tool {
        RuleToolView::Mock => RuleTool::Mock,
        RuleToolView::Redirect => RuleTool::Redirect,
        RuleToolView::Script => RuleTool::Script,
        RuleToolView::Expose => RuleTool::Expose,
    }
}

/// `control`: `flex h-[30px] shrink-0 items-center rounded-[6px] border border-line
/// font-mono text-[12px]`.
fn control(t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .h(px(30.))
        .flex_none()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(t.line)
        .font_family(assets::MONO)
        .text_size(px(12.))
}

/// A square control with an icon: `control w-[30px] justify-center text-muted
/// hover:bg-hover hover:text-fg`.
fn icon_control(
    id: &'static str,
    name: &'static str,
    label: impl Into<SharedString>,
    color: Hsla,
    t: &Tokens,
) -> gpui::Stateful<gpui::Div> {
    let label: SharedString = label.into();
    let fg = t.fg;
    control(t)
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .group(id)
        .w(px(30.))
        .justify_center()
        .hover(|s| s.bg(t.hover))
        .focus_visible(|s| s.shadow(focus_ring(t)))
        .tooltip(tooltip(label))
        .child(icon(name, px(14.), color).group_hover(id, move |s| s.text_color(fg)))
}

/// An element with `aria-haspopup`: gpui's div has no setter for it, so this wraps one
/// and adds it to the node the div writes. Everything else is the div's.
struct WithPopup<E> {
    inner: E,
    popup: HasPopup,
}

fn with_popup<E: Element>(inner: E, popup: HasPopup) -> WithPopup<E> {
    WithPopup { inner, popup }
}

/// So that it can be a tab stop (`widgets::reveal::stop`).
impl<E: Element + InteractiveElement> InteractiveElement for WithPopup<E> {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.inner.interactivity()
    }
}

impl<E: Element> Element for WithPopup<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        )
    }

    fn a11y_role(&self) -> Option<Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
        node.set_has_popup(self.popup);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder)
    }
}

pub struct TopBar {
    ui: Entity<Ui>,
    app: Entity<AppModel>,
    /// The press on the bar may become a window move (gpui-component's TitleBar does the
    /// same): set on mouse down unless a control took the press.
    moving: bool,
    /// The networks menu of the `+1` button, and what it says when it closes.
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    /// Where the `+1` button is, to open the menu under it.
    more_bounds: Bounds<Pixels>,
    more_hovered: bool,
    /// The press that closed the menu landed on `+1`: its click must not open it again
    /// (the TSX stops that press from reaching the menu).
    swallow_click: bool,
    _subscriptions: Vec<Subscription>,
}

impl TopBar {
    pub fn new(ui: Entity<Ui>, app: Entity<AppModel>, cx: &mut Context<Self>) -> Self {
        let compare = Compare::global(cx);
        let _subscriptions = vec![
            cx.observe(&ui, |_, _, cx| cx.notify()),
            // Diff's sides name the flows they came from.
            cx.observe(&compare, |_, _, cx| cx.notify()),
            cx.observe(&app, |this: &mut Self, _, cx| {
                if let Some((menu, _)) = &this.menu {
                    if let Some(items) = this.network_items(cx) {
                        menu.update(cx, |menu, cx| menu.set_items(items, cx));
                    }
                }
                cx.notify()
            }),
        ];
        Self {
            ui,
            app,
            moving: false,
            menu: None,
            more_bounds: Bounds::default(),
            more_hovered: false,
            swallow_click: false,
            _subscriptions,
        }
    }

    fn copy(&self, text: String, cx: &mut App) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
        self.ui
            .update(cx, |ui, cx| ui.show_toast(format!("Copied {text}"), cx));
    }

    /// The networks menu's items, from the status as it is now (TopBar.tsx builds them
    /// on every render, so a refresh shows in the open menu).
    fn network_items(&self, cx: &App) -> Option<Vec<MenuItem>> {
        let status = &self.app.read(cx).status.as_ref()?.engine;
        let port = status.port;
        let entry = |address: String, hint: String| {
            let ui = self.ui.clone();
            MenuEntry::new(address.clone(), move |_, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(address.clone()));
                ui.update(cx, |ui, cx| ui.show_toast(format!("Copied {address}"), cx));
            })
            .hint(hint)
        };
        let mut items: Vec<MenuItem> = status
            .networks
            .iter()
            .map(|network| entry(format!("{}:{port}", network.ip), network_name(network)).into())
            .collect();
        items.push(MenuItem::Separator);
        items.push(entry(format!("127.0.0.1:{port}"), THIS_MACHINE.to_string()).into());
        Some(items)
    }

    fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.swallow_click) {
            return;
        }
        if self.menu.take().is_some() {
            cx.notify();
            return;
        }
        // Networks come and go (a VPN switched on): look again before listing them.
        self.app
            .update(cx, |app, cx| app.refresh_status(cx))
            .detach();
        let Some(items) = self.network_items(cx) else {
            return;
        };
        let at = self.more_bounds.bottom_left() + gpui::point(px(0.), px(4.));
        let menu = ContextMenu::open(at, items, window, cx);
        let subscription = cx.subscribe(&menu, |this, menu, _: &gpui::DismissEvent, cx| {
            if this.menu.as_ref().is_some_and(|(open, _)| *open == menu) {
                this.menu = None;
                // A press on `+1` closed it: that click is the press's, not a new one.
                this.swallow_click = this.more_hovered;
                cx.notify();
            }
        });
        self.menu = Some((menu, subscription));
        cx.notify();
    }

    /// `Address`: the proxy's address with its state. The IP alone, or the whole address
    /// when the port is clicked; `+1` lists every network when this machine is on more.
    fn address(&self, with_state: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let app = self.app.read(cx);
        let is_mock = app.is_mock;
        let status = app.status.as_ref().map(|s| s.engine.clone());
        let running = status.as_ref().is_some_and(|s| s.running);
        let capturing = status.as_ref().is_some_and(|s| s.capturing);
        let error = status.as_ref().and_then(|s| s.error.clone());
        let networks = status
            .as_ref()
            .map(|s| s.networks.clone())
            .unwrap_or_default();
        let ip = status
            .as_ref()
            .and_then(|s| s.addresses.first().cloned())
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let port = status.as_ref().map_or(0, |s| s.port);
        let address = format!("{ip}:{port}");
        let shown = networks.iter().find(|n| n.ip == ip).cloned();
        let state = match (running, capturing) {
            (true, true) => "listening",
            (true, false) => "paused",
            (false, _) => "starting",
        };
        let menu_open = self.menu.is_some();
        let dot = if error.is_some() {
            t.err
        } else if running {
            if capturing {
                t.signal_dot
            } else {
                t.warn
            }
        } else {
            t.faint
        };

        // `rounded-[3px] hover:bg-tint`
        let copy_button = |id: &'static str, text: String, title: String, label: String| {
            let copied = text.clone();
            stop(
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label)
                    .rounded(px(3.))
                    .hover(|s| s.bg(t.tint))
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .tooltip(tooltip(title))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(copied.clone(), cx)))
                    .child(text),
            )
        };

        // `control min-w-0 gap-[7px] px-2.5`
        control(&t)
            .min_w_0()
            .gap(px(7.))
            .px(px(10.))
            .child(
                div()
                    .id("address-state")
                    .role(Role::Image)
                    .aria_label(if error.is_some() {
                        "not running"
                    } else {
                        state
                    })
                    .size(px(7.))
                    .flex_none()
                    .rounded_full()
                    .bg(dot),
            )
            .map(|this| match &error {
                Some(error) => this.child(
                    // `max-w-[320px] truncate text-err`, the error as its title.
                    div()
                        .id("address-error")
                        .max_w(px(320.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_color(t.err)
                        .tooltip(tooltip(error.clone()))
                        .child(error.clone()),
                ),
                None => this
                    .when(with_state || !running, |this| {
                        this.child(div().text_color(t.faint).child(state))
                    })
                    .when(running, |this| {
                        let ip_title = match &shown {
                            Some(network) => format!(
                                "Copy {ip} ({}, {})",
                                network_name(network),
                                network.interface
                            ),
                            None => format!("Copy {ip}"),
                        };
                        this.child(
                            div()
                                .flex()
                                .whitespace_nowrap()
                                .child(copy_button(
                                    "address-ip",
                                    ip.clone(),
                                    ip_title,
                                    format!("Copy the IP address {ip}"),
                                ))
                                .child(":")
                                .child(copy_button(
                                    "address-port",
                                    port.to_string(),
                                    format!("Copy {address}"),
                                    format!("Copy the proxy address {address}"),
                                )),
                        )
                    })
                    .when(running && networks.len() > 1, |this| {
                        // `-ml-1 rounded-[3px] px-1 text-[11px] hover:bg-tint
                        // hover:text-fg`, `bg-tint text-fg` while open, else `text-faint`.
                        // `aria-haspopup="menu" aria-expanded`
                        this.child(stop(with_popup(
                            div()
                                .id("address-more")
                                .aria_expanded(menu_open)
                                .role(Role::Button)
                                .aria_label(format!(
                                    "Show all {} addresses of {THIS_MACHINE}",
                                    networks.len()
                                ))
                                .ml(px(-4.))
                                .rounded(px(3.))
                                .px(px(4.))
                                .text_size(px(11.))
                                .map(|this| {
                                    if menu_open {
                                        this.bg(t.tint).text_color(t.fg)
                                    } else {
                                        this.text_color(t.faint)
                                    }
                                })
                                .hover(|s| s.bg(t.tint).text_color(t.fg))
                                .focus_visible(|s| s.shadow(focus_ring(&t)))
                                .tooltip(tooltip(format!(
                                    "{THIS_MACHINE_TITLE} is on more networks: list every address"
                                )))
                                .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                                    this.more_hovered = *hovered;
                                    if !*hovered {
                                        this.swallow_click = false;
                                    }
                                }))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default()
                                })
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.toggle_menu(window, cx)),
                                )
                                .on_prepaint({
                                    let this = cx.entity().downgrade();
                                    move |bounds, _, cx| {
                                        let _ =
                                            this.update(cx, |this, _| this.more_bounds = bounds);
                                    }
                                })
                                .child(format!("+{}", networks.len() - 1)),
                            HasPopup::Menu,
                        )))
                    }),
            })
            .when(is_mock, |this| {
                // `shrink-0 rounded-[3px] border border-warn/45 px-1 text-[10px] text-warn`
                this.child(
                    div()
                        .flex_none()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(t.warn.opacity(0.45))
                        .px(px(4.))
                        .text_size(px(10.))
                        .text_color(t.warn)
                        .child("mock data"),
                )
            })
            .children(self.menu.as_ref().map(|(menu, _)| menu.clone()))
    }
}

impl Render for TopBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let ui = self.ui.read(cx);
        let view = ui.view;
        let sources_visible = ui.sources_visible;
        let command_open = ui.command_open;
        let compare = Compare::global(cx);
        let ui = self.ui.read(cx);
        let summary = summary(view, ui, self.app.read(cx), Some(compare.read(cx)));
        let capturing = self
            .app
            .read(cx)
            .status
            .as_ref()
            .is_some_and(|s| s.engine.capturing);
        let ui = self.ui.clone();
        let app = self.app.clone();

        let left = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(img("mark.svg").size(px(22.)).flex_none())
            .child(
                // `text-[14px] font-semibold tracking-[-0.01em]`
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("proxyboy"),
            )
            // Only capture has the sources column.
            .when(view == View::Capture, |this| {
                let word = if sources_visible { "Hide" } else { "Show" };
                let ui = ui.clone();
                this.child(stop(
                    icon_control(
                        "sources-toggle",
                        "panel-left",
                        keys(&format!("{word} the sources column (⌥⌘S)")),
                        if sources_visible { t.fg } else { t.muted },
                        &t,
                    )
                    .ml(px(6.))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.toggle_sources(cx))),
                ))
            });

        let field = {
            let ui = ui.clone();
            // `flex h-[30px] w-full max-w-[680px] min-w-0 items-center gap-2.5
            // rounded-[6px] border border-strong bg-bg px-2.5 text-left font-mono
            // text-[12px] text-faint`
            // `aria-haspopup="dialog" aria-expanded`
            stop(with_popup(
                div()
                    .id("command-field")
                    .role(Role::Button)
                    .aria_label("Open the command bar")
                    .aria_expanded(command_open)
                    .flex()
                    .h(px(30.))
                    .w_full()
                    .max_w(px(680.))
                    .min_w_0()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.strong)
                    .bg(t.bg)
                    .px(px(10.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .text_color(t.faint)
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| ui.update(cx, |ui, cx| ui.set_command_open(true, cx)))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.signal_fg)
                            .child("›"),
                    )
                    .map(|this| {
                        let truncate = |text: SharedString| {
                            div()
                                .min_w_0()
                                .flex_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(text)
                        };
                        if view == View::Capture {
                            this.child(truncate(
                                "mock, redirect, script, expose, diff, trace, find…".into(),
                            ))
                        } else {
                            this.child(tag(view.name()).size(TagSize::S12))
                                .child(truncate(summary.into()).text_color(t.fg))
                        }
                    })
                    .child(kbd("⌘K")),
                HasPopup::Dialog,
            ))
        };

        let right = div()
            .id("top-bar-right")
            .flex()
            .min_w_0()
            .flex_none()
            .items_center()
            .gap(px(8.))
            // Not a drag region in the TSX.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .map(|this| {
                if view == View::Capture {
                    let (pair_ui, pause_app) = (ui.clone(), app.clone());
                    let pause = if capturing {
                        "Pause capture"
                    } else {
                        "Resume capture"
                    };
                    this.child(stop(
                        icon_control("pair", "qr-code", "Pair a device", t.muted, &t).on_click(
                            move |_, _, cx| {
                                pair_ui.update(cx, |ui, cx| {
                                    ui.open_tool_view(
                                        RuleToolView::Expose,
                                        ToolTarget {
                                            pair: Some(PairRequest { port: None }),
                                            ..ToolTarget::default()
                                        },
                                        cx,
                                    )
                                })
                            },
                        ),
                    ))
                    .child(self.address(true, cx))
                    .child(stop(
                        icon_control(
                            "capturing",
                            if capturing { "pause" } else { "play" },
                            pause,
                            t.muted,
                            &t,
                        )
                        .on_click(move |_, _, cx| {
                            pause_app.update(cx, |app, cx| app.set_capturing(!capturing, cx))
                        }),
                    ))
                    .child(stop(
                        icon_control(
                            "clear",
                            "trash-2",
                            "Clear flows and trace lines",
                            t.muted,
                            &t,
                        )
                        .on_click(|_, _, cx| bridge::host(cx).clear_flows(None)),
                    ))
                } else {
                    let ui = ui.clone();
                    // `control gap-[7px] px-2.5 text-muted hover:bg-hover hover:text-fg`
                    this.child(stop(
                        control(&t)
                            .id("back-to-capture")
                            .role(Role::Button)
                            .gap(px(7.))
                            .px(px(10.))
                            .text_color(t.muted)
                            .hover(|s| s.bg(t.hover).text_color(t.fg))
                            .focus_visible(|s| s.shadow(focus_ring(&t)))
                            .on_click(move |_, _, cx| {
                                ui.update(cx, |ui, cx| ui.set_view(View::Capture, cx))
                            })
                            .child("capture")
                            .child(kbd("esc")),
                    ))
                    .child(self.address(false, cx))
                }
            });

        // `flex h-[49px] shrink-0 items-center gap-3.5 border-b border-line bg-panel
        // pr-3.5`, `pl-[84px]` on a Mac and `pl-3.5` on Windows.
        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .h(TOP_BAR_HEIGHT)
            .pl(if IS_WINDOWS {
                px(14.)
            } else {
                TRAFFIC_LIGHTS_WIDTH
            })
            .pr(px(14.))
            .border_b_1()
            .border_color(t.line)
            .bg(t.panel)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, _| this.moving = !window.default_prevented()),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.moving = false),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.moving = false;
                } else if this.moving {
                    this.moving = false;
                    window.start_window_move();
                }
            }))
            .on_double_click(|_, window, _| window.titlebar_double_click())
            .child(left)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .flex_1()
                    .justify_center()
                    .child(field),
            )
            .child(right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn the_field_says_what_the_view_is_working_on(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let app = cx.new(|_| AppModel::default());
        let line = |view: View, cx: &mut TestAppContext| {
            cx.read(|cx| summary(view, ui.read(cx), app.read(cx), None))
        };
        assert_eq!(line(View::Rule(RuleToolView::Mock), cx), "no mock yet");
        assert_eq!(
            line(View::Rule(RuleToolView::Expose), cx),
            "no exposed port yet"
        );
        assert_eq!(line(View::Diff, cx), "two JSON bodies");
        assert_eq!(line(View::Trace, cx), "all tags · lines and flows");
        ui.update(cx, |ui, cx| {
            ui.set_trace_filter(
                |filter| {
                    filter.text = " cart ".into();
                    filter.tags = vec!["net".into(), "ui".into()];
                    filter.levels = vec![TraceLevel::Warn, TraceLevel::Error];
                    filter.show_requests = false;
                },
                cx,
            )
        });
        assert_eq!(
            line(View::Trace, cx),
            "\"cart\" · net ui · warn error · lines only"
        );
    }
}
