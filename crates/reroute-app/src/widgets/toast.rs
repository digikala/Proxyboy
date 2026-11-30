//! The toast of `src/App.tsx`: one line at a fixed spot near the bottom, over
//! everything (`fixed bottom-12 left-1/2 z-50 max-w-[80%] -translate-x-1/2 rounded-lg
//! border border-strong bg-menu px-3.5 py-2 text-[12px] shadow-drop`). `Ui.toast` holds
//! the text and its 2600 ms timer (ui.ts `showToast`); the frame draws this while it is
//! set.

use gpui::{deferred, div, prelude::*, px, relative, App, Role, SharedString, Window};

use super::drop_shadow;
use crate::theme::ActiveTokens as _;

/// Above dialogs (priority 10 and up) and context menus (`views::context_menu`), as the
/// toast's `z-50` comes after the menu's in the page.
const PRIORITY: usize = 100;

#[derive(IntoElement)]
pub struct Toast {
    message: SharedString,
}

pub fn toast(message: impl Into<SharedString>) -> Toast {
    Toast {
        message: message.into(),
    }
}

impl RenderOnce for Toast {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        // The row spans the window so the box can be centred in it.
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(48.))
            .flex()
            .justify_center()
            .child(
                deferred(
                    // `role="status"`
                    div()
                        .id("toast")
                        .role(Role::Status)
                        .max_w(relative(0.8))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(t.strong)
                        .bg(t.menu)
                        .px(px(14.))
                        .py(px(8.))
                        .text_size(px(12.))
                        .text_color(t.fg)
                        .shadow(drop_shadow(&t))
                        .child(self.message),
                )
                .with_priority(PRIORITY),
            )
    }
}
