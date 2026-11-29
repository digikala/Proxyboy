//! `Switch` of `src/components/ui.tsx`. On is lime: Proxyboy is doing something.
//!
//! Hand-rendered, as the TSX draws it: `flex h-4 w-7 shrink-0 items-center rounded-full
//! p-0.5 disabled:opacity-50`, `justify-end bg-signal` on, `justify-start bg-switch-off`
//! off, a `h-3 w-3 rounded-full bg-on-signal` thumb. gpui-component's `Switch` was the
//! first choice (ARCHITECTURE.md §7), but it fades only the track when disabled, draws
//! its focus style after a click and has a tooltip of its own; this one fades as a
//! whole, shows focus only from the keyboard and uses the app's tooltip.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, ElementId, MouseButton, Role, SharedString, StyleRefinement, Toggled,
    Window,
};
use gpui_component::StyledExt as _;

use super::{focus_ring, reveal::stop_if, tooltip::tooltip};
use crate::theme::ActiveTokens as _;

type OnChange = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    label: SharedString,
    disabled: bool,
    on_change: OnChange,
    style: StyleRefinement,
}

/// `label` is the switch's tooltip and accessible name (`title` and `aria-label`).
/// `on_change` gets the value asked for; the owner stores it and re-renders.
pub fn switch(
    id: impl Into<ElementId>,
    checked: bool,
    label: impl Into<SharedString>,
    disabled: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Switch {
    Switch {
        id: id.into(),
        checked,
        label: label.into(),
        disabled,
        on_change: Rc::new(on_change),
        style: StyleRefinement::default(),
    }
}

impl Styled for Switch {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let checked = self.checked;
        let enabled = !self.disabled;
        let on_change = self.on_change;
        let switch = div()
            .id(self.id)
            .role(Role::Switch)
            .aria_label(self.label.clone())
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .flex_none()
            .items_center()
            .h(px(16.))
            .w(px(28.))
            .rounded_full()
            .p(px(2.))
            .map(|this| {
                if checked {
                    this.justify_end().bg(t.signal)
                } else {
                    this.justify_start().bg(t.switch_off)
                }
            })
            .when(!enabled, |this| this.opacity(0.5))
            .when(enabled, |this| {
                this.focus_visible(|s| s.shadow(focus_ring(&t)))
                    // A click does not take the focus (WebKit), so no focus style after it.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_change(&!checked, window, cx);
                    })
            })
            .tooltip(tooltip(self.label))
            .refine_style(&self.style)
            .child(div().size(px(12.)).rounded_full().bg(t.on_signal));
        stop_if(enabled, switch)
    }
}
