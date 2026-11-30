//! `UnsavedBar` of `src/features/rules/RuleScreen.tsx`: one bar, when something is
//! waiting for the unsaved edits to be settled. The rule screens and Connect show it.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, ClickEvent, Div, FocusHandle, MouseButton, Role, Stateful, Window,
};

use crate::theme::Tokens;
use crate::widgets::focus_ring;
use crate::widgets::reveal::{reveal, stop, Reveal};

/// What the unsaved bar was answered with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Save,
    Discard,
    Stay,
}

/// A `Button size="sm"` (raised or ghost) that the bar can put the focus on.
fn bar_button(
    id: &'static str,
    label: &'static str,
    raised: bool,
    focus: Option<&FocusHandle>,
    t: &Tokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Reveal<Stateful<Div>> {
    let ring = focus_ring(t);
    let button = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(24.))
        .rounded(px(5.))
        .px(px(9.))
        .border_1()
        .border_color(t.strong)
        .text_size(px(12.))
        .whitespace_nowrap()
        .map(|this| {
            if raised {
                let (hover, active) = (t.raised_hover, t.raised_active);
                this.bg(t.raised)
                    .text_color(t.fg)
                    .hover(move |s| s.bg(hover))
                    .active(move |s| s.bg(active))
            } else {
                let (hover, fg) = (t.hover, t.fg);
                this.text_color(t.muted)
                    .hover(move |s| s.bg(hover).text_color(fg))
            }
        })
        .focus_visible(move |s| s.shadow(ring))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(on_click)
        .child(label);
    // A `<button>` is a tab stop; one the owner focuses tracks the owner's handle, which
    // has to say so itself.
    match focus {
        Some(focus) => {
            let focus = focus.clone().tab_stop(true);
            reveal(&focus, button.track_focus(&focus))
        }
        None => stop(button),
    }
}

/// `UnsavedBar`: `flex flex-wrap items-center gap-2 rounded-lg border border-warn/45
/// bg-panel px-3 py-2 text-[12px]`. Save has the focus when it appears: the owner focuses
/// `save_focus` once the bar is on screen.
pub fn unsaved_bar(
    noun: &str,
    save_focus: &FocusHandle,
    t: &Tokens,
    on_choice: impl Fn(Choice, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_choice = Rc::new(on_choice);
    let choose = |choice: Choice| {
        let on_choice = on_choice.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| on_choice(choice, window, cx)
    };
    div()
        .id("unsaved-bar")
        .role(Role::AlertDialog)
        .aria_label("Unsaved edits")
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.warn.opacity(0.45))
        .bg(t.panel)
        .px(px(12.))
        .py(px(8.))
        .text_size(px(12.))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex_basis(px(200.))
                .child(format!("This {noun} has unsaved edits.")),
        )
        .child(bar_button(
            "unsaved-save",
            "Save",
            true,
            Some(save_focus),
            t,
            choose(Choice::Save),
        ))
        .child(bar_button(
            "unsaved-discard",
            "Discard",
            false,
            None,
            t,
            choose(Choice::Discard),
        ))
        .child(bar_button(
            "unsaved-stay",
            "Stay",
            false,
            None,
            t,
            choose(Choice::Stay),
        ))
}
