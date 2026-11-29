//! `Kbd` of `src/components/ui.tsx`: a key hint, as in "⌘K". Written the Mac way; on
//! Windows it is shown as "Ctrl+K" (`keys` of platform.ts).

use gpui::{div, prelude::*, px, App, SharedString, StyleRefinement, Window};
use gpui_component::StyledExt as _;

use crate::assets;
use crate::theme::ActiveTokens as _;
use proxyboy_logic::platform::keys;

#[derive(IntoElement)]
pub struct Kbd {
    keys: SharedString,
    bare: bool,
    style: StyleRefinement,
}

/// `font-mono text-[10px] text-faint`, in a `rounded-[3px] border border-strong
/// px-[5px] py-px` box unless bare.
pub fn kbd(hint: &str) -> Kbd {
    Kbd {
        keys: keys(hint).into(),
        bare: false,
        style: StyleRefinement::default(),
    }
}

impl Kbd {
    /// Without the box: beside a button's label and in menus.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
}

impl Styled for Kbd {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Kbd {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        div()
            .flex_none()
            .whitespace_nowrap()
            .font_family(assets::MONO)
            .text_size(px(10.))
            .text_color(t.faint)
            .when(!self.bare, |this| {
                this.rounded(px(3.))
                    .border_1()
                    .border_color(t.strong)
                    .px(px(5.))
                    .py(px(1.))
            })
            .refine_style(&self.style)
            .child(self.keys)
    }
}
