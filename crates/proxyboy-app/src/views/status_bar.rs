//! `StatusBar` of `src/components/StatusBar.tsx`: the bar under every view. What the view
//! holds on the left (its children), the `follow` toggle for the views that list what
//! arrives, "system proxy on" while the system sends its traffic here, and on the right
//! the view's keys, each drawn as a button that does the same.
//!
//! At the far right, `UpdateNotice`: the "Update to x.y.z" button, while a newer version
//! is known.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, Animation, AnimationExt as _, AnyElement, App, Entity, FontWeight, Role,
    SharedString, Toggled, Window,
};

use crate::assets;
use crate::model::app::AppModel;
use crate::model::ui::{Dialog, Ui};
use crate::model::update::UpdateModel;
use crate::theme::ActiveTokens as _;
use crate::widgets::focus_ring;
use crate::widgets::reveal::stop;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::platform::{keys, OS};

type OnHint = Rc<dyn Fn(&mut Window, &mut App)>;

/// A key and what it does (`HintSpec`).
#[derive(Clone)]
pub struct Hint {
    pub keys: &'static str,
    pub does: SharedString,
    pub on_click: OnHint,
}

pub fn hint(
    keys: &'static str,
    does: impl Into<SharedString>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Hint {
    Hint {
        keys,
        does: does.into(),
        on_click: Rc::new(on_click),
    }
}

#[derive(IntoElement)]
pub struct StatusBar {
    ui: Entity<Ui>,
    app: Entity<AppModel>,
    hints: Vec<Hint>,
    follow: bool,
    children: Vec<AnyElement>,
}

pub fn status_bar(ui: &Entity<Ui>, app: &Entity<AppModel>) -> StatusBar {
    StatusBar {
        ui: ui.clone(),
        app: app.clone(),
        hints: Vec::new(),
        follow: false,
        children: Vec::new(),
    }
}

impl StatusBar {
    pub fn hints(mut self, hints: Vec<Hint>) -> Self {
        self.hints = hints;
        self
    }

    /// Adds the toggle that keeps the newest row selected.
    pub fn follow(mut self) -> Self {
        self.follow = true;
        self
    }
}

impl ParentElement for StatusBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let following = self.ui.read(cx).follow;
        let system_proxy = self
            .app
            .read(cx)
            .status
            .as_ref()
            .is_some_and(|status| status.system_proxy_enabled);
        let ui = self.ui.clone();

        // `flex shrink-0 items-center gap-4 border-t border-line bg-panel px-3.5 py-[5px]
        // font-mono text-[11px] text-faint`
        div()
            .debug_selector(|| "status-bar".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .border_t_1()
            .border_color(t.line)
            .bg(t.panel)
            .px(px(14.))
            .py(px(5.))
            .font_family(assets::MONO)
            .text_size(px(11.))
            .text_color(t.faint)
            .child(
                // `min-w-0 truncate`
                div()
                    .flex()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .children(self.children),
            )
            .when(self.follow, |this| {
                // `shrink-0 hover:text-fg`, `font-semibold text-fg` while on.
                this.child(stop(
                    div()
                        .id("status-follow")
                        // `<button aria-pressed>`
                        .role(Role::Button)
                        .aria_label("follow")
                        .aria_toggled(if following {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                        .focus_visible(|s| s.shadow(focus_ring(&t)))
                        .flex_none()
                        .when(following, |this| {
                            this.font_weight(FontWeight::SEMIBOLD).text_color(t.fg)
                        })
                        .hover(|s| s.text_color(t.fg))
                        .tooltip(tooltip(if following {
                            "The newest row stays selected as traffic arrives. Click to stop."
                        } else {
                            "Keep the newest row selected as traffic arrives"
                        }))
                        .on_click(move |_, _, cx| {
                            ui.update(cx, |ui, cx| ui.set_follow(!following, cx))
                        })
                        .child("follow"),
                ))
            })
            .when(system_proxy, |this| {
                this.child(
                    div()
                        .id("status-system-proxy")
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(t.signal_fg)
                        .tooltip(tooltip(format!(
                            "{OS} sends its HTTP and HTTPS traffic through this proxy"
                        )))
                        .child("system proxy on"),
                )
            })
            .child(
                // `ml-auto flex shrink-0 items-center gap-3.5`
                div()
                    .ml_auto()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(14.))
                    .children(self.hints.into_iter().map(|hint| {
                        let on_click = hint.on_click.clone();
                        let label: SharedString =
                            format!("{} {}", keys(hint.keys), hint.does).into();
                        stop(
                            div()
                                .id(SharedString::from(format!("hint-{}", hint.keys)))
                                .role(Role::Button)
                                .aria_label(label.clone())
                                .focus_visible(|s| s.shadow(focus_ring(&t)))
                                .flex_none()
                                .whitespace_nowrap()
                                .hover(|s| s.text_color(t.fg))
                                .on_click(move |_, window, cx| on_click(window, cx))
                                .child(label),
                        )
                    })),
            )
            .children(update_notice(&self.ui, cx))
    }
}

/// `UpdateNotice`: shown only while a newer version is known; opens the update dialog.
fn update_notice(ui: &Entity<Ui>, cx: &App) -> Option<impl IntoElement> {
    let t = cx.tokens().clone();
    let check = UpdateModel::global(cx)?.read(cx).check.clone()?;
    if !check.update_available {
        return None;
    }
    let latest = check.latest_version.unwrap_or_default();
    let ui = ui.clone();
    let dot = px(7.);
    // `-my-[3px] flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border
    // border-wire bg-wire-bg py-px pl-1.5 pr-2 font-semibold text-wire hover:bg-wire
    // hover:text-panel`
    Some(stop(
        div()
            .id("update-notice")
            .group("update-notice")
            .role(Role::Button)
            .focus_visible(|s| s.shadow(focus_ring(&t)))
            .my(px(-3.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .whitespace_nowrap()
            .rounded_full()
            .border_1()
            .border_color(t.wire)
            .bg(t.wire_bg)
            .py(px(1.))
            .pl(px(6.))
            .pr(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.wire)
            .hover(|s| s.bg(t.wire).text_color(t.panel))
            .tooltip(tooltip(format!(
                "Version {latest} is out (you have {}). Click for what changed.",
                check.current_version
            )))
            .on_click(move |_, _, cx| {
                ui.update(cx, |ui, cx| ui.open_dialog(Some(Dialog::Update), cx))
            })
            .child(
                // `relative flex h-[7px] w-[7px]`: a ring that leaves the dot a few times,
                // and the dot in the text's colour.
                div()
                    .relative()
                    .flex_none()
                    .size(dot)
                    .child(div().absolute().rounded_full().bg(t.wire).with_animation(
                        "update-ping",
                        Animation::new(PING * PINGS),
                        move |ring, delta| {
                            let (scale, opacity) = ping(delta);
                            let size = 7. * scale;
                            let inset = (7. - size) / 2.;
                            ring.top(px(inset))
                                .left(px(inset))
                                .size(px(size))
                                .opacity(opacity)
                        },
                    ))
                    .child(
                        div()
                            .absolute()
                            .size(dot)
                            .rounded_full()
                            .bg(t.wire)
                            .group_hover("update-notice", |s| s.bg(t.panel)),
                    ),
            )
            .child(format!("Update to {latest}")),
    ))
}

/// `.update-ping` of index.css: 1.6 s, four times.
const PING: Duration = Duration::from_millis(1600);
const PINGS: u32 = 4;

/// The ring at `delta` of the whole animation: `@keyframes update-ping` grows it to 2.4
/// times and fades it out by 75% of each round, on `cubic-bezier(0, 0, 0.2, 1)`. Once
/// the rounds are over it sits under the dot again, as CSS leaves it.
fn ping(delta: f32) -> (f32, f32) {
    let round = (delta * PINGS as f32).fract();
    if round >= 0.75 {
        return (2.4, 0.);
    }
    let eased = ease_out(round / 0.75);
    (1. + 1.4 * eased, 1. - eased)
}

/// `cubic-bezier(0, 0, 0.2, 1)`: find the curve's t for x by bisection, then its y.
fn ease_out(x: f32) -> f32 {
    let curve_x = |t: f32| 3. * (1. - t) * t * t * 0.2 + t * t * t;
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if curve_x(mid) < x {
            low = mid;
        } else {
            high = mid;
        }
    }
    let t = (low + high) / 2.;
    3. * (1. - t) * t * t + t * t * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_grows_and_fades_each_round_and_rests_under_the_dot() {
        assert_eq!(ping(0.), (1., 1.));
        let (scale, opacity) = ping(0.5 / PINGS as f32);
        assert!(scale > 1.7 && scale < 2.4 && opacity > 0. && opacity < 0.5);
        assert_eq!(ping(0.8 / PINGS as f32), (2.4, 0.));
        assert_eq!(ping(1.), (1., 1.));
    }

    #[test]
    fn the_easing_keeps_its_ends() {
        assert!(ease_out(0.).abs() < 1e-3);
        assert!((ease_out(1.) - 1.).abs() < 1e-3);
        assert!(ease_out(0.5) > 0.5);
    }
}
