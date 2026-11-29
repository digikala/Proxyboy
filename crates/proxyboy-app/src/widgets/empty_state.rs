//! `EmptyState` of `src/components/ui.tsx`: `flex h-full items-center justify-center p-6
//! text-center text-faint`.

use gpui::{div, px, Div, ParentElement as _, SharedString, Styled as _};

use crate::theme::Tokens;

pub fn empty_state(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .h_full()
        .items_center()
        .justify_center()
        .p(px(24.))
        .text_center()
        .text_color(t.faint)
        .child(text.into())
}
