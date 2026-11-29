//! `Card` of `src/components/ui.tsx`: `rounded-lg border border-line bg-panel`.

use gpui::{div, px, Div, Styled as _};

use crate::theme::Tokens;

pub fn card(t: &Tokens) -> Div {
    div()
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
}
