//! `FilterChip` of `src/components/ui.tsx`: a toggle in a row of filters, inverted while
//! on.

use gpui::{
    div, prelude::*, px, App, ClickEvent, ElementId, FontWeight, MouseButton, Role, SharedString,
    Toggled, Window,
};

use super::button::OnClick;
use super::{focus_ring, reveal::stop, tooltip::tooltip};
use crate::theme::ActiveTokens as _;

#[derive(IntoElement)]
pub struct FilterChip {
    id: ElementId,
    active: bool,
    label: SharedString,
    title: Option<SharedString>,
    on_click: Option<OnClick>,
}

pub fn filter_chip(
    id: impl Into<ElementId>,
    active: bool,
    label: impl Into<SharedString>,
) -> FilterChip {
    FilterChip {
        id: id.into(),
        active,
        label: label.into(),
        title: None,
        on_click: None,
    }
}

impl FilterChip {
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(std::rc::Rc::new(handler));
        self
    }
}

impl RenderOnce for FilterChip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        // `h-6 shrink-0 rounded-[4px] border px-[9px] text-[11px] whitespace-nowrap`;
        // on `border-fg bg-fg font-semibold text-bg`, off `border-strong text-muted
        // hover:text-fg`.
        let chip = div()
            .id(self.id)
            .role(Role::Button)
            // `aria-pressed`
            .aria_toggled(if self.active {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .flex_none()
            .items_center()
            .h(px(24.))
            .rounded(px(4.))
            .border_1()
            .px(px(9.))
            .text_size(px(11.))
            .whitespace_nowrap()
            .map(|this| {
                if self.active {
                    this.border_color(t.fg)
                        .bg(t.fg)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.bg)
                } else {
                    this.border_color(t.strong)
                        .text_color(t.muted)
                        .hover(|s| s.text_color(t.fg))
                }
            })
            .focus_visible(|s| s.shadow(focus_ring(&t)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when_some(self.on_click, |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(self.title, |this, title| this.tooltip(tooltip(title)))
            .child(self.label);
        stop(chip)
    }
}
