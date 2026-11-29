//! `LiveChip` of `src/components/ui.tsx`: a rule or port that is on, `verb` in weight,
//! the rest beside it. A button when it has somewhere to go, otherwise a label (`small`
//! for the state beside a title). The text truncates when the chip is given a width
//! (`.max_w_full()`, as ExposeScreen.tsx's `max-w-full` with a `truncate` span).

use gpui::{
    div, prelude::*, px, App, ClickEvent, ElementId, FontWeight, MouseButton, Role, SharedString,
    StyleRefinement, Window,
};
use gpui_component::StyledExt as _;

use super::button::OnClick;
use super::{focus_ring, reveal::stop_if, tooltip::tooltip};
use crate::assets;
use crate::theme::ActiveTokens as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Signal,
    /// A port that opened with a warning.
    Warn,
    /// A port that could not open.
    Err,
}

#[derive(IntoElement)]
pub struct LiveChip {
    id: ElementId,
    verb: Option<SharedString>,
    text: Option<SharedString>,
    tone: Tone,
    small: bool,
    title: Option<SharedString>,
    on_click: Option<OnClick>,
    style: StyleRefinement,
}

pub fn live_chip(id: impl Into<ElementId>) -> LiveChip {
    LiveChip {
        id: id.into(),
        verb: None,
        text: None,
        tone: Tone::default(),
        small: false,
        title: None,
        on_click: None,
        style: StyleRefinement::default(),
    }
}

impl LiveChip {
    pub fn verb(mut self, verb: impl Into<SharedString>) -> Self {
        self.verb = Some(verb.into());
        self
    }

    /// The `children` of the TSX.
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(std::rc::Rc::new(handler));
        self
    }
}

impl Styled for LiveChip {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for LiveChip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        // CHIP_TONE: `border-signal-line bg-signal-bg text-signal-fg`,
        // `border-warn/45 bg-transparent text-warn`, `border-err/45 bg-err-bg text-err`.
        let (border, bg, fg) = match self.tone {
            Tone::Signal => (t.signal_line, Some(t.signal_bg), t.signal_fg),
            Tone::Warn => (t.warn.opacity(0.45), None, t.warn),
            Tone::Err => (t.err.opacity(0.45), Some(t.err_bg), t.err),
        };
        let muted_text = self.verb.is_some() && self.tone == Tone::Signal;
        // `inline-flex shrink-0 items-center gap-1.5 border font-mono text-[11px]
        // whitespace-nowrap`; small `rounded-[3px] px-2 py-0.5`, else `h-[22px]
        // rounded-[4px] px-2`.
        let clickable = self.on_click.is_some();
        let chip = div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .border_1()
            .font_family(assets::MONO)
            .text_size(px(11.))
            .whitespace_nowrap()
            .px(px(8.))
            .map(|this| {
                if self.small {
                    this.rounded(px(3.)).py(px(2.))
                } else {
                    this.h(px(22.)).rounded(px(4.))
                }
            })
            .border_color(border)
            .when_some(bg, |this, bg| this.bg(bg))
            .text_color(fg)
            .min_w_0()
            .when_some(self.on_click, |this, handler| {
                this.role(Role::Button)
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(self.title, |this, title| this.tooltip(tooltip(title)))
            .refine_style(&self.style)
            .when_some(self.verb, |this, verb| {
                this.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(verb),
                )
            })
            .when_some(self.text, |this, text| {
                this.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(muted_text, |this| this.text_color(t.muted))
                        .child(text),
                )
            });
        stop_if(clickable, chip)
    }
}
