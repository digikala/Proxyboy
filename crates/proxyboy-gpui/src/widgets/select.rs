//! `Select` of `src/components/ui.tsx`, on gpui-component's `Select` (the popup, its
//! keys and its scrolling). The trigger is styled as the field (`fieldClass`, `h-[30px]
//! text-[12px] px-2` or small `h-6 text-[11px] px-1.5`); the list draws on the menu
//! surface with `bg-select` on the chosen row (`theme::map_colors`).
//!
//! The owner keeps the `Entity<SelectState<..>>` and subscribes to its
//! `SelectEvent::Confirm(value)`, the `onChange` of the TSX.

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, Focusable as _, SharedString, Window,
};
use gpui_component::select::{Select, SelectItem, SelectState};
use gpui_component::{IndexPath, Sizable as _, Size};

use super::reveal::{reveal, Reveal};
use crate::assets;
use crate::theme::ActiveTokens as _;

/// An `<option>`: the value it stands for and its label.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectOption {
    pub value: SharedString,
    pub label: SharedString,
}

impl SelectOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

impl SelectItem for SelectOption {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    /// The chosen option in the trigger, always in fg: gpui-component paints a disabled
    /// select's text in its secondary colour (faint here), where the field stays `text-fg`
    /// and only fades (`disabled:opacity-50`).
    fn display_title(&self) -> Option<AnyElement> {
        Some(FgText(self.label.clone()).into_any_element())
    }

    fn value(&self) -> &SharedString {
        &self.value
    }
}

pub type Options = Vec<SelectOption>;

#[derive(IntoElement)]
struct FgText(SharedString);

impl RenderOnce for FgText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div().text_color(cx.tokens().fg).child(self.0)
    }
}

/// The state of a select over `options` with `selected` chosen.
pub fn select_state(
    options: Options,
    selected: &str,
    window: &mut Window,
    cx: &mut Context<SelectState<Options>>,
) -> SelectState<Options> {
    let index = options
        .iter()
        .position(|option| option.value.as_ref() == selected)
        .map(IndexPath::new);
    SelectState::new(options, index, window, cx)
}

/// `disabled:opacity-50`, as the field. A scroll container around it brings it into view
/// when the keyboard focuses it (`widgets::reveal`).
pub fn select(
    state: &Entity<SelectState<Options>>,
    small: bool,
    disabled: bool,
    cx: &App,
) -> Reveal<Select<Options>> {
    let t = cx.tokens();
    let select = Select::new(state)
        .with_size(if small { Size::Small } else { Size::Medium })
        .disabled(disabled)
        .opacity(if disabled { 0.5 } else { 1. })
        .h(px(if small { 24. } else { 30. }))
        .px(px(if small { 6. } else { 8. }))
        .rounded(px(5.))
        .border_color(t.strong)
        .bg(t.field)
        .text_color(t.fg)
        .font_family(assets::MONO)
        .text_size(px(if small { 11. } else { 12. }));
    reveal(&state.read(cx).focus_handle(cx), select)
}

impl Reveal<Select<Options>> {
    /// `aria-label`.
    pub fn accessibility_label(self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.inner(|select| select.accessibility_label(label))
    }
}
