//! `Tag` of `src/components/ui.tsx`: the mark of a flow that a rule touched, and of the
//! verb that is active. The only solid lime in the app.

use gpui::{div, prelude::*, px, App, FontWeight, SharedString, StyleRefinement, Window};
use gpui_component::StyledExt as _;

use super::caption::tracked;
use crate::assets;
use crate::theme::ActiveTokens as _;

/// The type size: 10 on a flow, or that of the text around it in the command field (12)
/// and the command bar (14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TagSize {
    #[default]
    S10,
    S12,
    S14,
}

#[derive(IntoElement)]
pub struct Tag {
    text: SharedString,
    size: TagSize,
    style: StyleRefinement,
}

pub fn tag(text: impl Into<SharedString>) -> Tag {
    Tag {
        text: text.into(),
        size: TagSize::default(),
        style: StyleRefinement::default(),
    }
}

impl Tag {
    pub fn size(mut self, size: TagSize) -> Self {
        self.size = size;
        self
    }
}

impl Styled for Tag {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Tag {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        // TAG_SIZE: `px-1.5 text-[10px] leading-[14px] tracking-[0.03em]`,
        // `px-1.5 text-[12px] leading-[16px]`, `px-[7px] text-[14px] leading-[19px]`.
        let (pad, size, leading) = match self.size {
            TagSize::S10 => (6., 10., 14.),
            TagSize::S12 => (6., 12., 16.),
            TagSize::S14 => (7., 14., 19.),
        };
        let text = match self.size {
            TagSize::S10 => tracked(&self.text, px(0.3)).into_any_element(),
            _ => div().child(self.text).into_any_element(),
        };
        // `inline-block shrink-0 rounded-[3px] bg-signal py-px font-mono font-semibold
        // whitespace-nowrap text-on-signal`
        div()
            .flex()
            .flex_none()
            .rounded(px(3.))
            .bg(t.signal)
            .py(px(1.))
            .px(px(pad))
            .font_family(assets::MONO)
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .text_color(t.on_signal)
            .text_size(px(size))
            .line_height(px(leading))
            .refine_style(&self.style)
            .child(text)
    }
}
