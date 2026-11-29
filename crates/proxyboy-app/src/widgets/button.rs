//! `Button` of `src/components/ui.tsx`.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, FontWeight, MouseButton, Role,
    SharedString, StyleRefinement, Toggled, Window,
};
use gpui_component::StyledExt as _;

use super::{focus_ring, reveal::stop_if, tooltip::tooltip};
use crate::theme::ActiveTokens as _;

/// A click handler, as the widgets take it.
pub type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Raised,
    Ghost,
    /// The outline of something done or live, not a call to action.
    Signal,
    Danger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    #[default]
    Md,
    Sm,
    Xs,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    title: Option<SharedString>,
    /// `aria-label`: the name when the visible label does not say enough.
    label: Option<SharedString>,
    /// `aria-pressed`, for a button that stays on.
    pressed: Option<bool>,
    on_click: Option<OnClick>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

/// A button; its label and anything beside it (an icon, a `Kbd`) are its children.
pub fn button(id: impl Into<ElementId>) -> Button {
    Button {
        id: id.into(),
        variant: ButtonVariant::default(),
        size: ButtonSize::default(),
        disabled: false,
        title: None,
        label: None,
        pressed: None,
        on_click: None,
        children: Vec::new(),
        style: StyleRefinement::default(),
    }
}

impl Button {
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The `title` attribute: a tooltip.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// `aria-label`.
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// `aria-pressed`.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = Some(pressed);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        // `h-7 rounded-[5px] px-2.5`, `h-6 rounded-[5px] px-[9px]`,
        // `h-[22px] rounded-[4px] px-2 text-[11px]`; the type is `text-[12px]` otherwise.
        let (height, radius, pad, size) = match self.size {
            ButtonSize::Md => (28., 5., 10., 12.),
            ButtonSize::Sm => (24., 5., 9., 12.),
            ButtonSize::Xs => (22., 4., 8., 11.),
        };
        let enabled = !self.disabled;
        let variant = self.variant;
        let button = div()
            .id(self.id)
            .role(Role::Button)
            .when_some(self.label, |this, label| this.aria_label(label))
            .when_some(self.pressed, |this, pressed| {
                this.aria_toggled(if pressed {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .border_1()
            .text_size(px(size))
            .whitespace_nowrap()
            .h(px(height))
            .rounded(px(radius))
            .px(px(pad))
            .map(|this| match variant {
                // `border-strong bg-raised text-fg hover:bg-raised-hover active:bg-raised-active`
                ButtonVariant::Raised => this
                    .border_color(t.strong)
                    .bg(t.raised)
                    .text_color(t.fg)
                    .when(enabled, |this| {
                        this.hover(|s| s.bg(t.raised_hover))
                            .active(|s| s.bg(t.raised_active))
                    }),
                // `border-strong bg-transparent text-muted hover:bg-hover hover:text-fg`
                ButtonVariant::Ghost => this
                    .border_color(t.strong)
                    .text_color(t.muted)
                    .when(enabled, |this| {
                        this.hover(|s| s.bg(t.hover).text_color(t.fg))
                    }),
                // `border-signal-line bg-transparent font-medium text-signal-fg
                // hover:bg-signal-bg`
                ButtonVariant::Signal => this
                    .border_color(t.signal_line)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.signal_fg)
                    .when(enabled, |this| this.hover(|s| s.bg(t.signal_bg))),
                // `border-strong bg-transparent text-err hover:bg-err-bg`
                ButtonVariant::Danger => this
                    .border_color(t.strong)
                    .text_color(t.err)
                    .when(enabled, |this| this.hover(|s| s.bg(t.err_bg))),
            })
            // `disabled:opacity-40`
            .when(!enabled, |this| this.opacity(0.4))
            .when(enabled, |this| {
                this.focus_visible(|s| s.shadow(focus_ring(&t)))
                    // A click does not take the focus (WebKit leaves it where it was), and
                    // a press on a button in the top bar is not a window move.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            })
            .when_some(self.on_click.filter(|_| enabled), |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(self.title, |this, title| this.tooltip(tooltip(title)))
            .refine_style(&self.style)
            .children(self.children);
        stop_if(enabled, button)
    }
}
