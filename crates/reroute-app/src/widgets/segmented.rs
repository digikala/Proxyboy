//! `Segmented` of `src/components/ui.tsx`: one of a few, side by side. The chosen
//! segment is inverted against the page.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, ElementId, FontWeight, MouseButton, Role, SharedString,
    StyleRefinement, Toggled, Window,
};
use gpui_component::StyledExt as _;

use super::{focus_ring, reveal::stop_if};
use crate::theme::ActiveTokens as _;

pub struct SegmentedOption<T> {
    pub id: T,
    pub label: SharedString,
    pub disabled: bool,
}

impl<T> SegmentedOption<T> {
    pub fn new(id: T, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            label: label.into(),
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

type OnChange<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Segmented<T: Clone + PartialEq + 'static> {
    id: ElementId,
    options: Vec<SegmentedOption<T>>,
    value: T,
    label: SharedString,
    small: bool,
    on_change: Option<OnChange<T>>,
    style: StyleRefinement,
}

/// `label` says what is being chosen, for assistive technology (`role="group"
/// aria-label`).
pub fn segmented<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    options: Vec<SegmentedOption<T>>,
    value: T,
    label: impl Into<SharedString>,
) -> Segmented<T> {
    Segmented {
        id: id.into(),
        options,
        value,
        label: label.into(),
        small: false,
        on_change: None,
        style: StyleRefinement::default(),
    }
}

impl<T: Clone + PartialEq + 'static> Segmented<T> {
    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Styled for Segmented<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for Segmented<T> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let count = self.options.len();
        let small = self.small;
        // `inline-flex shrink-0 overflow-hidden rounded-[5px] border border-strong`,
        // `h-6 text-[11px]` small, `h-[30px] text-[12px]` otherwise.
        div()
            .id(self.id)
            .role(Role::Group)
            .aria_label(self.label)
            .flex()
            .flex_none()
            .overflow_hidden()
            .rounded(px(5.))
            .border_1()
            .border_color(t.strong)
            .h(px(if small { 24. } else { 30. }))
            .text_size(px(if small { 11. } else { 12. }))
            .refine_style(&self.style)
            .children(self.options.into_iter().enumerate().map(|(i, option)| {
                let chosen = option.id == self.value;
                let enabled = !option.disabled;
                let on_change = self.on_change.clone();
                let id = option.id.clone();
                // `whitespace-nowrap disabled:opacity-40`, `px-2.5` small or `px-3`,
                // `border-l border-strong` after the first; chosen `bg-fg font-semibold
                // text-bg`, else `text-muted hover:bg-hover hover:text-fg`.
                let segment = div()
                    .id(i)
                    .role(Role::Button)
                    // `aria-pressed`
                    .aria_toggled(if chosen {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .px(px(if small { 10. } else { 12. }))
                    .when(i > 0, |this| this.border_l_1().border_color(t.strong))
                    // The container clips to its rounded corners only as a rectangle, so the
                    // end segments round their own outer corners (5px less the border).
                    .when(i == 0, |this| this.rounded_l(px(4.)))
                    .when(i + 1 == count, |this| this.rounded_r(px(4.)))
                    .map(|this| {
                        if chosen {
                            this.bg(t.fg)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.bg)
                        } else {
                            this.text_color(t.muted).when(enabled, |this| {
                                this.hover(|s| s.bg(t.hover).text_color(t.fg))
                            })
                        }
                    })
                    .when(!enabled, |this| this.opacity(0.4))
                    .when(enabled, |this| {
                        this.focus_visible(|s| s.shadow(focus_ring(&t)))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .when_some(on_change, |this, handler| {
                                this.on_click(move |_, window, cx| handler(&id, window, cx))
                            })
                    })
                    .child(option.label);
                stop_if(enabled, segment)
            }))
    }
}
