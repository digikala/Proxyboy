//! `IconButton` of `src/components/ui.tsx`: a square button showing only an icon; its
//! label is the tooltip (`title`) and what assistive technology reads.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, ClickEvent, ElementId, MouseButton, Pixels, Role, SharedString,
    StyleRefinement, Window,
};
use gpui_component::StyledExt as _;

use super::button::OnClick;
use super::{focus_ring, icon, reveal::stop_if, tooltip::tooltip};
use crate::theme::ActiveTokens as _;

#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: SharedString,
    icon_size: Pixels,
    label: SharedString,
    active: bool,
    disabled: bool,
    on_click: Option<OnClick>,
    style: StyleRefinement,
}

/// `icon` is a lucide name ("x", "pause") drawn at `icon_size`, as the TSX passes
/// `<X size={15} />` as the child.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<SharedString>,
    icon_size: Pixels,
    label: impl Into<SharedString>,
) -> IconButton {
    IconButton {
        id: id.into(),
        icon: icon.into(),
        icon_size,
        label: label.into(),
        active: false,
        disabled: false,
        on_click: None,
        style: StyleRefinement::default(),
    }
}

impl IconButton {
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for IconButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for IconButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let enabled = !self.disabled;
        // The icon takes the button's text colour: muted, fg on hover or while active.
        let group: SharedString = format!("icon-button-{:?}", self.id).into();
        let color = if self.active { t.fg } else { t.muted };
        // `inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-[5px]
        // text-muted hover:bg-hover hover:text-fg disabled:opacity-40`, `bg-select
        // text-fg` while active.
        let button = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(5.))
            .when(self.active, |this| this.bg(t.select))
            .when(enabled, |this| {
                this.hover(|s| s.bg(t.hover))
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            })
            .when(!enabled, |this| this.opacity(0.4))
            .when_some(self.on_click.filter(|_| enabled), |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .tooltip(tooltip(self.label))
            .refine_style(&self.style)
            .child(
                icon(&self.icon, self.icon_size, color).when(enabled, |this| {
                    this.group_hover(group, |s| s.text_color(t.fg))
                }),
            );
        stop_if(enabled, button)
    }
}
