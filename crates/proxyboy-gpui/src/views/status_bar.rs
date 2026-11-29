//! `StatusBar` of `src/components/StatusBar.tsx`: the bar under every view. What the view
//! holds on the left (its children), the `follow` toggle for the views that list what
//! arrives, "system proxy on" while the system sends its traffic here, and on the right
//! the view's keys, each drawn as a button that does the same.
//!
//! `UpdateNotice` (the "Update to x.y.z" button at the far right) reads the update store
//! of WP21, which adds it here.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, Entity, FontWeight, Role, SharedString, Toggled, Window,
};

use crate::assets;
use crate::logic::platform::{keys, OS};
use crate::model::app::AppModel;
use crate::model::ui::Ui;
use crate::theme::ActiveTokens as _;
use crate::widgets::focus_ring;
use crate::widgets::tooltip::tooltip;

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
                this.child(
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
                        .tab_index(0)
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
                )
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
                        div()
                            .id(SharedString::from(format!("hint-{}", hint.keys)))
                            .role(Role::Button)
                            .aria_label(label.clone())
                            .tab_index(0)
                            .focus_visible(|s| s.shadow(focus_ring(&t)))
                            .flex_none()
                            .whitespace_nowrap()
                            .hover(|s| s.text_color(t.fg))
                            .on_click(move |_, window, cx| on_click(window, cx))
                            .child(label)
                    })),
            )
    }
}
