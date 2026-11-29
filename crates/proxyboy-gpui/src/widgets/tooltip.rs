//! The `title` attribute of the web UI: the system's tooltip there, gpui-component's
//! `Tooltip` here, on the menu surface the app's other popups use.

use gpui::{px, AnyView, App, SharedString, Styled as _, Window};
use gpui_component::tooltip::Tooltip;

use crate::theme::ActiveTokens as _;

/// For `.tooltip(..)` on any interactive element.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text: SharedString = text.into();
    move |window, cx| {
        let t = cx.tokens().clone();
        Tooltip::new(text.clone())
            .bg(t.menu)
            .border_color(t.strong)
            .text_color(t.fg)
            .text_size(px(12.))
            .build(window, cx)
    }
}
