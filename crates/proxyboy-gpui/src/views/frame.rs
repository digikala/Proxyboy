//! The window frame of `src/App.tsx`: top bar, the view, status bar. WP0 spike: every
//! region is a placeholder in its real size and colours (TopBar.tsx, Sources.tsx,
//! FlowTable.tsx, Inspector.tsx, StatusBar.tsx); WP7 to WP10 fill them in.

use gpui::{
    div, prelude::*, px, Context, Entity, FontWeight, MouseButton, MouseMoveEvent, Pixels,
    SharedString, Subscription, Window,
};

use gpui_component::InteractiveElementExt as _;

use crate::assets;
use crate::model::app::AppModel;
use crate::theme::{self, ActiveTokens, Tokens};

/// TopBar.tsx: `h-[49px]`.
pub const TOP_BAR_HEIGHT: Pixels = px(49.);
/// TopBar.tsx: `pl-[84px]`, the room macOS draws the traffic lights in.
const TRAFFIC_LIGHTS_WIDTH: Pixels = px(84.);
/// The traffic lights' top edge. tauri.conf.json says (18, 24), but tao and gpui read y
/// differently: tao grows the title bar to the button height plus y and leaves the
/// buttons where AppKit put them in it, which centres them in the 49px bar; gpui puts
/// the buttons' top edge at y. This is the y that centres the 14px buttons in the bar.
pub const TRAFFIC_LIGHT_Y: Pixels = px(17.5);
/// App.tsx: the sources column starts 228px wide, the inspector (right) 416px.
const SOURCES_WIDTH: Pixels = px(228.);
const INSPECTOR_WIDTH: Pixels = px(416.);
/// App.tsx `minOther`: what the pane beside the sources (640) and beside the inspector
/// (380) keep when the window is too small for both.
const SOURCES_MIN_OTHER: Pixels = px(640.);
const INSPECTOR_MIN_OTHER: Pixels = px(380.);
/// Splitter.tsx: the divider is its own 1px `bg-line` element between the panes.
const DIVIDER: Pixels = px(1.);

pub struct Frame {
    /// The press on the top bar may become a window move (gpui-component's TitleBar does
    /// the same): set on mouse down unless a control took the press.
    moving: bool,
    app: Entity<AppModel>,
    _observe_app: Subscription,
}

impl Frame {
    pub fn new(app: Entity<AppModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |_, window, cx| {
            theme::system_appearance_changed(window.appearance(), cx);
        })
        .detach();
        let _observe_app = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            moving: false,
            app,
            _observe_app,
        }
    }

    /// The listening chip of TopBar.tsx in words, until WP7 draws it: the engine's state
    /// and the address, or the error that stopped it.
    fn status_text(&self, cx: &Context<Self>) -> (SharedString, bool) {
        let Some(status) = &self.app.read(cx).status else {
            return ("starting".into(), false);
        };
        let engine = &status.engine;
        if let Some(error) = &engine.error {
            return (error.clone().into(), true);
        }
        if !engine.running {
            return ("starting".into(), false);
        }
        let state = if engine.capturing {
            "listening"
        } else {
            "paused"
        };
        let ip = engine.addresses.first().map_or("127.0.0.1", String::as_str);
        (format!("{state} {ip}:{}", engine.port).into(), false)
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (status, failed) = self.status_text(cx);
        div()
            .id("top-bar")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .h(TOP_BAR_HEIGHT)
            .pl(if cfg!(target_os = "macos") {
                TRAFFIC_LIGHTS_WIDTH
            } else {
                px(14.)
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
            .child(placeholder("top bar", t.faint))
            .child(placeholder(status, if failed { t.err } else { t.faint }))
    }
}

fn placeholder(name: impl Into<SharedString>, color: gpui::Hsla) -> impl IntoElement {
    div()
        .font_family(assets::MONO)
        .text_size(px(11.))
        .text_color(color)
        .child(name.into())
}

fn region(name: &'static str, color: gpui::Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_w_0()
        .min_h_0()
        .child(placeholder(name, color))
}

/// The sources and inspector widths in a window `width` wide. Splitter.tsx caps the fixed
/// pane at `calc(100% - minOther)` of its container, so in a small window the side panes
/// give way and the table keeps its room.
fn column_widths(width: Pixels) -> (Pixels, Pixels) {
    let sources = SOURCES_WIDTH.min((width - SOURCES_MIN_OTHER).max(px(0.)));
    let work = width - sources - DIVIDER;
    let inspector = INSPECTOR_WIDTH.min((work - INSPECTOR_MIN_OTHER).max(px(0.)));
    (sources, inspector)
}

/// Splitter.tsx's separator. The drag and keys come with the Splitter widget (WP6).
fn divider(color: gpui::Hsla) -> impl IntoElement {
    div().w(DIVIDER).flex_none().bg(color)
}

/// LiveRules.tsx with nothing on: the strip is drawn on every render of Capture, so the
/// columns start below it. The chips and the skipped-hosts button are WP11.
fn live_rules(t: &Tokens) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(t.line)
        .px(px(14.))
        .py(px(6.))
        .font_family(assets::MONO)
        .text_size(px(11.))
        // ui.tsx Caption: mono 10px, faint, uppercase. gpui has no letter spacing, so
        // `tracking-[0.08em]` is left to the Caption widget (WP6).
        .child(
            div()
                .text_size(px(10.))
                .text_color(t.faint)
                .child("LIVE RULES"),
        )
        .child(div().text_color(t.faint).child("no rules on"))
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (sources, inspector) = column_widths(window.viewport_size().width);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.bg)
            .text_color(t.fg)
            .font_family(assets::SANS)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(13.))
            .line_height(gpui::relative(1.35))
            .child(self.top_bar(cx))
            .child(live_rules(&t))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        region("sources", t.faint)
                            .w(sources)
                            .flex_none()
                            .bg(t.sidebar),
                    )
                    .child(divider(t.line))
                    .child(region("flow table", t.faint).flex_1())
                    .child(divider(t.line))
                    .child(
                        region("inspector", t.faint)
                            .w(inspector)
                            .flex_none()
                            .bg(t.panel),
                    ),
            )
            .child(
                // StatusBar.tsx: px-3.5 py-[5px], mono 11px, faint, on panel.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(16.))
                    .px(px(14.))
                    .py(px(5.))
                    .border_t_1()
                    .border_color(t.line)
                    .bg(t.panel)
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .child("status bar"),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inspector_gives_way_in_a_small_window() {
        // The default window: both side panes at their own width.
        assert_eq!(column_widths(px(1440.)), (px(228.), px(416.)));
        // The minimum window: the table keeps 380 of the 671 beside the sources.
        assert_eq!(column_widths(px(900.)), (px(228.), px(291.)));
        // Narrower than the sources pane allows (Splitter's cap, not reachable at the
        // window's minimum): the sources give way too.
        assert_eq!(column_widths(px(800.)), (px(160.), px(259.)));
    }
}
