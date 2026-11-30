//! `Field` of `src/components/ui.tsx`: a control with its label above it. In the web UI
//! the label is a real `<label>`, so clicking it reaches the control; here a click on
//! the label focuses the control's focus handle when one is given.

use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, FocusHandle, SharedString, StyleRefinement,
    Window,
};
use gpui_component::StyledExt as _;

use crate::theme::ActiveTokens as _;

#[derive(IntoElement)]
pub struct Field {
    id: ElementId,
    label: SharedString,
    hint: Option<SharedString>,
    focus: Option<FocusHandle>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

pub fn field(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Field {
    Field {
        id: id.into(),
        label: label.into(),
        hint: None,
        focus: None,
        children: Vec::new(),
        style: StyleRefinement::default(),
    }
}

impl Field {
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The control's focus handle, for the label to reach it.
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }
}

impl ParentElement for Field {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Field {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Field {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let focus = self.focus;
        // `flex min-w-0 flex-col gap-1.5`, the label `flex min-w-0 flex-col gap-1.5
        // text-[11px] text-muted`, the hint `text-[11px] text-faint`.
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(6.))
            .refine_style(&self.style)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .text_color(t.muted)
                    .child(
                        div()
                            .id(self.id)
                            .child(self.label)
                            .when_some(focus, |this, focus| {
                                this.on_click(move |_, window, cx| window.focus(&focus, cx))
                            }),
                    )
                    .children(self.children),
            )
            .when_some(self.hint, |this, hint| {
                this.child(div().text_size(px(11.)).text_color(t.faint).child(hint))
            })
    }
}
