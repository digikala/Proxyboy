//! `Checkbox` of `src/components/ui.tsx`: a checkbox with an optional text label;
//! clicking either toggles it.
//!
//! Hand-rendered, not gpui-component's `Checkbox`: that one fills a ticked box with the
//! theme's `primary`, which the signal rule keeps off lime, while a ticked box here is
//! `bg-signal`. The tick is lucide's check at `strokeWidth={3.5}` (icons/check-bold.svg).

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, MouseButton, Role, SharedString,
    StyleRefinement, Toggled, Window,
};
use gpui_component::StyledExt as _;

use super::{focus_ring, icon, reveal::stop_if, tooltip::tooltip};
use crate::theme::ActiveTokens as _;

type OnChange = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    label: Vec<AnyElement>,
    /// The accessible name: the plain label, or `aria_label` for a rich one.
    name: Option<SharedString>,
    disabled: bool,
    title: Option<SharedString>,
    on_change: Option<OnChange>,
    style: StyleRefinement,
}

pub fn checkbox(id: impl Into<ElementId>, checked: bool) -> Checkbox {
    Checkbox {
        id: id.into(),
        checked,
        label: Vec::new(),
        name: None,
        disabled: false,
        title: None,
        on_change: None,
        style: StyleRefinement::default(),
    }
}

impl Checkbox {
    /// A plain text label.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        let label: SharedString = label.into();
        self.name = Some(label.clone());
        self.label.push(label.into_any_element());
        self
    }

    /// The accessible name when the label is made of several pieces.
    pub fn aria_label(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Gets the value asked for (`!checked`).
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Checkbox {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.label.extend(elements);
    }
}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let checked = self.checked;
        let enabled = !self.disabled;
        // `inline-flex items-center gap-2 text-left align-middle`, `text-[12px]` unless
        // the caller sizes it, `opacity-50` when disabled.
        let checkbox = div()
            .id(self.id)
            .role(Role::CheckBox)
            .when_some(self.name, |this, name| this.aria_label(name))
            .aria_toggled(if checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .when(!enabled, |this| this.opacity(0.5))
            .when(enabled, |this| {
                this.focus_visible(|s| s.shadow(focus_ring(&t)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            })
            .when_some(self.on_change.filter(|_| enabled), |this, handler| {
                this.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    handler(&!checked, window, cx);
                })
            })
            .when_some(self.title, |this, title| this.tooltip(tooltip(title)))
            .refine_style(&self.style)
            .child(
                // `flex h-[14px] w-[14px] shrink-0 items-center justify-center rounded-[3px]
                // border`: `border-signal bg-signal text-on-signal` ticked, else
                // `border-strong bg-field`. The tick stays and is only hidden.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(14.))
                    .rounded(px(3.))
                    .border_1()
                    .map(|this| {
                        if checked {
                            this.border_color(t.signal).bg(t.signal)
                        } else {
                            this.border_color(t.strong).bg(t.field)
                        }
                    })
                    .child(
                        icon("check-bold", px(11.), t.on_signal)
                            .when(!checked, |this| this.invisible()),
                    ),
            )
            .when(!self.label.is_empty(), |this| {
                // `<span>{label}</span>`
                this.child(div().flex().items_baseline().children(self.label))
            });
        stop_if(enabled, checkbox)
    }
}
