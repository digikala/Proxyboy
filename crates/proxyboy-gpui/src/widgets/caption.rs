//! `Caption` of `src/components/ui.tsx`: section label and column header, small, mono,
//! uppercase, faint (`font-mono text-[10px] tracking-[0.08em] text-faint uppercase`).
//! Also `tracked`, the letter spacing gpui does not have, which `Tag` uses as well.

use gpui::{
    div, prelude::*, px, AnyElement, App, Div, Pixels, SharedString, StyleRefinement, Window,
};
use gpui_component::StyledExt as _;

use crate::assets;
use crate::theme::ActiveTokens as _;

/// Text with CSS `letter-spacing`: gpui's text system has no tracking, so each character
/// is its own box and the gap between them is the spacing. CSS also puts the spacing
/// after the last letter, hence the right padding. Meant for the few short labels that
/// the design tracks (captions, tags), not for running text.
pub fn tracked(text: &str, spacing: Pixels) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(spacing)
        .pr(spacing)
        .whitespace_nowrap()
        .children(text.chars().map(|ch| {
            // A space alone shapes to nothing in a box of its own; a no-break space
            // keeps its width.
            let ch = if ch == ' ' { '\u{a0}' } else { ch };
            div().flex_none().child(SharedString::from(ch.to_string()))
        }))
}

/// `tracking-[0.08em]` at 10px.
const TRACKING: Pixels = px(0.8);

#[derive(IntoElement)]
pub struct Caption {
    text: SharedString,
    truncate: bool,
    style: StyleRefinement,
}

/// A caption; the text is shown upper-cased, as `uppercase` does.
pub fn caption(text: impl Into<SharedString>) -> Caption {
    Caption {
        text: text.into(),
        truncate: false,
        style: StyleRefinement::default(),
    }
}

impl Caption {
    /// `className="truncate"`: one line ending in "…" when it does not fit. Tracking
    /// draws a box per character, which cannot end in an ellipsis, so a truncating
    /// caption is set without it (0.8px less per character).
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
}

impl Styled for Caption {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Caption {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let faint = cx.tokens().faint;
        let upper = self.text.to_uppercase();
        let text: AnyElement = if self.truncate {
            div().min_w_0().truncate().child(upper).into_any_element()
        } else {
            tracked(&upper, TRACKING).into_any_element()
        };
        div()
            .flex()
            .min_w_0()
            .overflow_hidden()
            .font_family(assets::MONO)
            .text_size(px(10.))
            .text_color(faint)
            .refine_style(&self.style)
            .child(text)
    }
}
