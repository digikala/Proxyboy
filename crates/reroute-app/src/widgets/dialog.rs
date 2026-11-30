//! `Dialog` of `src/components/ui.tsx`: a modal over a `bg-scrim`, `p-6` from the
//! window's edges, `rounded-[10px] border border-strong bg-menu shadow-drop`, `width`
//! (880 by default) but never wider than the window allows, a 44px title row with a
//! Close button, the body scrolling, and an optional footer.
//!
//! As in React it is an element the owner renders while the dialog is open (App.tsx's
//! `Dialogs`), on gpui-base's unstyled modal host: that gives the focus trap, Escape and
//! a press on the scrim (anywhere on it) closing it, and the layering. gpui-component's
//! styled `Dialog` (`WindowExt::open_dialog`) is not used: it draws its own shadow over
//! the caller's, so `shadow-drop` and High contrast's ring were lost, and it ignores
//! presses on the top 34px of the scrim.
//!
//! Dialogs stack: pass each its place with `layer`; only the top one closes on Escape.
//! The dialog takes the focus when it appears and gives it back to what had it when it
//! closes itself (Escape, the scrim, Close). `on_close` is the TSX's `onClose`: the
//! owner stops rendering the dialog there.
//!
//! Q4 of ARCHITECTURE.md, for the record: in gpui-component 0.11 the dialog, sheet and
//! notification layers are a `RootPlugin` that `gpui_component::init` registers and
//! `Root` renders by itself; the app makes no call for them.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, FocusHandle, FontWeight, MouseButton,
    SharedString, Window,
};

use super::drop_shadow;
use super::icon_button::icon_button;
use crate::theme::ActiveTokens as _;

type OnClose = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Dialog {
    id: ElementId,
    title: SharedString,
    width: f32,
    layer: usize,
    topmost: bool,
    footer: Option<AnyElement>,
    on_close: OnClose,
    children: Vec<AnyElement>,
}

/// The body is the dialog's children.
pub fn dialog(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Dialog {
    Dialog {
        id: id.into(),
        title: title.into(),
        width: 880.,
        layer: 0,
        topmost: true,
        footer: None,
        on_close: Rc::new(|_, _| {}),
        children: Vec::new(),
    }
}

impl Dialog {
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// The footer row (`flex shrink-0 items-center gap-2 border-t border-line px-4
    /// py-2.5`), e.g. a Close button pushed right.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Rc::new(on_close);
        self
    }

    /// Its place among open dialogs (0 at the bottom), and whether it is the top one.
    pub fn layer(mut self, index: usize, topmost: bool) -> Self {
        self.layer = index;
        self.topmost = topmost;
        self
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// What a dialog keeps while it is open.
struct Opened {
    focus: FocusHandle,
    /// What had the focus when it opened (`document.activeElement`).
    previous: Option<FocusHandle>,
    focused: bool,
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let opened = window.use_keyed_state(self.id.clone(), cx, |window, cx| Opened {
            focus: cx.focus_handle(),
            previous: window.focused(cx),
            focused: false,
        });
        let focus = opened.read(cx).focus.clone();
        if !opened.read(cx).focused {
            opened.update(cx, |opened, _| opened.focused = true);
            let focus = focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }

        let close: OnClose = {
            let opened = opened.clone();
            let on_close = self.on_close.clone();
            Rc::new(move |window, cx| {
                let (focus, previous) = {
                    let opened = opened.read(cx);
                    (opened.focus.clone(), opened.previous.clone())
                };
                if focus.contains_focused(window, cx) {
                    if let Some(previous) = previous {
                        window.focus(&previous, cx);
                    }
                }
                on_close(window, cx);
            })
        };
        let on_dismiss = close.clone();
        let on_other_button = close.clone();
        let topmost = self.topmost;

        let surface = div()
            .id((self.id.clone(), "surface"))
            .occlude()
            .flex()
            .flex_col()
            // `style={{ width, maxWidth: '100%' }}`, `max-h-full`
            .w(px(self.width))
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(t.strong)
            .bg(t.menu)
            .text_color(t.fg)
            .shadow(drop_shadow(&t))
            .child(
                // `flex h-11 shrink-0 items-center justify-between border-b border-line
                // pr-2 pl-4`, the title `text-[15px] font-semibold`
                div()
                    .flex()
                    .flex_none()
                    .h(px(44.))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.line)
                    .pr(px(8.))
                    .pl(px(16.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .child(
                        icon_button((self.id.clone(), "close"), "x", px(15.), "Close")
                            .on_click(move |_, window, cx| close(window, cx)),
                    ),
            )
            .child(
                // `min-h-0 flex-1 overflow-auto`
                div()
                    .id((self.id.clone(), "body"))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .children(self.children),
            )
            .when_some(self.footer, |this, footer| {
                this.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .border_t_1()
                        .border_color(t.line)
                        .px(px(16.))
                        .py(px(10.))
                        .child(footer),
                )
            });

        // `fixed inset-0 z-40 flex items-center justify-center bg-scrim p-6`
        gpui_base::Dialog::new(cx)
            .focus_handle(focus)
            .layer(self.layer, self.topmost)
            .accessibility_label(self.title)
            .close_on_escape(true)
            .close_on_backdrop_press(true)
            .backdrop(
                div()
                    .absolute()
                    .size_full()
                    .bg(t.scrim)
                    // `onMouseDown={onClose}` closes on any button; gpui-base's backdrop
                    // takes only the left one, so the others are handled here first.
                    .on_any_mouse_down(move |event, window, cx| {
                        if topmost && event.button != MouseButton::Left {
                            cx.stop_propagation();
                            on_other_button(window, cx);
                        }
                    }),
            )
            // Enter is the focused control's, not "confirm the dialog".
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .on_close(move |_, window, cx| on_dismiss(window, cx))
            .p(px(24.))
            .popup(surface)
    }
}
