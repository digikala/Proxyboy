//! `TextInput` of `src/components/ui.tsx`, on gpui-component's `Input` (IME, selection,
//! undo and the clipboard come with it). `fieldClass`: `rounded-[5px] border
//! border-strong bg-field font-mono text-fg placeholder:text-faint focus:border-wire
//! focus:outline-none disabled:opacity-50`; `small` is the 24px size of a top bar row.
//!
//! The focused border is the theme's `ring` (wire) and the placeholder its
//! `muted_foreground` (faint), both set in `theme::map_colors`.

use gpui::{px, App, Context, Entity, Focusable as _, SharedString, Styled, Window};
use gpui_component::input::{Input, InputState};
use gpui_component::{Sizable as _, Size};

use super::reveal::{reveal, Reveal};
use crate::assets;
use crate::theme::ActiveTokens as _;

/// The field's state, made once by the view that owns the field. The web UI's
/// `spellCheck={false} autoComplete="off" autoCorrect="off"` are the defaults here.
pub fn input_state(
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    InputState::new(window, cx).placeholder(placeholder)
}

/// The field, styled as `TextInput`: `h-[30px] text-[12px] px-2.5`, or small `h-6
/// text-[11px] px-2`. A scroll container around it brings it into view when the
/// keyboard focuses it (`widgets::reveal`).
pub fn text_input(
    state: &Entity<InputState>,
    small: bool,
    disabled: bool,
    cx: &App,
) -> Reveal<Input> {
    let t = cx.tokens();
    let input = Input::new(state)
        .with_size(if small { Size::Small } else { Size::Medium })
        .disabled(disabled);
    // `Input::h` sets a multi-line editor's height; the frame's is `Styled::h`.
    let input = Styled::h(input, px(if small { 24. } else { 30. }))
        .px(px(if small { 8. } else { 10. }))
        .py(px(0.))
        .rounded(px(5.))
        .border_color(t.strong)
        .bg(t.field)
        .text_color(t.fg)
        .font_family(assets::MONO)
        .text_size(px(if small { 11. } else { 12. }))
        // `disabled:opacity-50`
        .opacity(if disabled { 0.5 } else { 1. });
    reveal(&state.read(cx).focus_handle(cx), input)
}

impl Reveal<Input> {
    /// `aria-label`.
    pub fn aria_label(self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.inner(|input| input.aria_label(label))
    }
}
