//! The small parts of `src/features/connect/parts.tsx` (`CardButton`, `ConnectCard`,
//! `CardNote`, `ErrorLine`, `copyText`), the inline `Mono` of cards.tsx as runs of one
//! paragraph (`Rich`), and `UnsavedBar` of `src/features/rules/RuleScreen.tsx`, which
//! Connect shows while something waits on its unsaved settings.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, px, AnyElement, App, Bounds, ClickEvent, ClipboardItem, Div,
    ElementId, Entity, FocusHandle, FontWeight, HighlightStyle, Hsla, InteractiveText, MouseButton,
    Pixels, Role, SharedString, Stateful, StyledText, UnderlineStyle, Window,
};

use crate::assets;
use crate::model::ui::Ui;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::focus_ring;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardVariant {
    Ghost,
    /// Done: the outline of something Proxyboy did.
    Signal,
}

/// The 24px, 11px button inside a card: `inline-flex h-6 shrink-0 items-center
/// justify-center rounded-[5px] border px-2.5 text-[11px] whitespace-nowrap
/// disabled:opacity-40`, ghost `border-strong text-muted hover:bg-hover hover:text-fg`,
/// signal `border-signal-line text-signal-fg hover:bg-signal-bg`. The label is the
/// caller's child.
pub fn card_button(
    id: impl Into<ElementId>,
    variant: CardVariant,
    disabled: bool,
    t: &Tokens,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let enabled = !disabled;
    let ring = focus_ring(t);
    div()
        .id(id)
        .role(Role::Button)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(24.))
        .rounded(px(5.))
        .border_1()
        .px(px(10.))
        .text_size(px(11.))
        .whitespace_nowrap()
        .map(|this| match variant {
            CardVariant::Ghost => {
                this.border_color(t.strong)
                    .text_color(t.muted)
                    .when(enabled, |this| {
                        let (hover, fg) = (t.hover, t.fg);
                        this.hover(move |s| s.bg(hover).text_color(fg))
                    })
            }
            CardVariant::Signal => this
                .border_color(t.signal_line)
                .text_color(t.signal_fg)
                .when(enabled, |this| {
                    let bg = t.signal_bg;
                    this.hover(move |s| s.bg(bg))
                }),
        })
        .when(!enabled, |this| this.opacity(0.4))
        .when(enabled, |this| {
            this.tab_index(0)
                .focus_visible(move |s| s.shadow(ring))
                // A click leaves the focus where it was, as WebKit does with a button.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(on_click)
        })
}

/// Where a card was laid out last, so the screen can scroll it into view.
pub type BoundsCell = Rc<Cell<Bounds<Pixels>>>;

/// Records the bounds of the element it is put in (which must be `relative`).
pub fn bounds_probe(cell: &BoundsCell) -> impl IntoElement {
    let cell = cell.clone();
    canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {})
        .absolute()
        .size_full()
}

/// One of the four cards: `flex min-w-0 flex-col gap-3 rounded-lg border border-line
/// bg-panel p-4`, its header `flex min-h-6 items-center gap-2`. The heading takes the
/// focus when the screen is asked for this card.
pub fn connect_card(
    t: &Tokens,
    title: &'static str,
    aside: Option<&'static str>,
    action: Option<AnyElement>,
    heading: &FocusHandle,
    bounds: &BoundsCell,
) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .min_w_0()
        .gap(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .p(px(16.))
        .child(bounds_probe(bounds))
        .child(
            div()
                .flex()
                .min_h(px(24.))
                .items_center()
                .gap(px(8.))
                .child(
                    // `<h2 tabIndex={-1}>`, no outline when focused.
                    div()
                        .track_focus(heading)
                        .min_w_0()
                        .flex_1()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when_some(aside, |this, aside| {
                    this.child(
                        div()
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child(aside),
                    )
                })
                .children(action),
        )
}

/// The sentence at the foot of a card, pushed to the bottom so the four notes line up:
/// `mt-auto text-[12px] text-muted`.
pub fn card_note(t: &Tokens) -> Div {
    div().mt_auto().text_size(px(12.)).text_color(t.muted)
}

/// A failure, in words the host gave: `text-[12px] break-words text-err`.
pub fn error_line(t: &Tokens, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_size(px(12.))
        .text_color(t.err)
        .child(text.into())
}

/// copyText of parts.tsx. gpui's `write_to_clipboard` reports no failure, so the toast
/// is always the one that says it worked; the web UI's other one, "Could not copy to the
/// clipboard", has no path here.
pub fn copy_text(ui: &Entity<Ui>, text: String, done: &'static str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    ui.update(cx, |ui, cx| ui.show_toast(done, cx));
}

/// A paragraph with runs of their own colour or in mono (`<Mono>` of cards.tsx), wrapped
/// as one text.
type OnLink = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Rich {
    id: ElementId,
    text: String,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    mono: Vec<Range<usize>>,
    links: Vec<(Range<usize>, OnLink)>,
}

/// `id` is needed only when the paragraph holds a link.
pub fn rich(id: impl Into<ElementId>) -> Rich {
    Rich {
        id: id.into(),
        text: String::new(),
        highlights: Vec::new(),
        mono: Vec::new(),
        links: Vec::new(),
    }
}

impl Rich {
    pub fn text(mut self, text: &str) -> Self {
        self.text.push_str(text);
        self
    }

    fn push(&mut self, text: &str) -> Range<usize> {
        let start = self.text.len();
        self.text.push_str(text);
        start..self.text.len()
    }

    pub fn colored(mut self, text: &str, color: Hsla) -> Self {
        let range = self.push(text);
        self.highlights.push((
            range,
            HighlightStyle {
                color: Some(color),
                ..HighlightStyle::default()
            },
        ));
        self
    }

    /// `<Mono>`: `font-mono text-fg`.
    pub fn mono(mut self, text: &str, fg: Hsla) -> Self {
        let start = self.text.len();
        self = self.colored(text, fg);
        self.mono.push(start..self.text.len());
        self
    }

    /// An inline `<button>` that reads as a link: `color`, underlined when `underline`.
    pub fn link(
        mut self,
        text: &str,
        color: Hsla,
        underline: bool,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        let range = self.push(text);
        self.highlights.push((
            range.clone(),
            HighlightStyle {
                color: Some(color),
                underline: underline.then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(color),
                    wavy: false,
                }),
                ..HighlightStyle::default()
            },
        ));
        self.links.push((range, Rc::new(on_click)));
        self
    }
}

impl RenderOnce for Rich {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mono = SharedString::from(assets::MONO);
        let text = StyledText::new(self.text)
            .with_highlights(self.highlights)
            .with_font_family_overrides(self.mono.into_iter().map(move |r| (r, mono.clone())));
        if self.links.is_empty() {
            return text.into_any_element();
        }
        let (ranges, actions): (Vec<_>, Vec<_>) = self.links.into_iter().unzip();
        // The link is a `<button>` in the web UI: Tab reaches it, Enter or Space runs it.
        // The paragraph takes that focus; a mouse click goes to the link's own range.
        let by_key = actions[0].clone();
        let ring = focus_ring(cx.tokens());
        div()
            .id(self.id)
            .tab_index(0)
            .focus_visible(move |s| s.shadow(ring))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |event, window, cx| {
                if event.is_keyboard() {
                    by_key(window, cx)
                }
            })
            .child(
                InteractiveText::new("text", text)
                    .on_click(ranges, move |ix, window, cx| actions[ix](window, cx)),
            )
            .into_any_element()
    }
}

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
) -> Stateful<Div> {
    let ring = focus_ring(t);
    div()
        .id(id)
        .role(Role::Button)
        .when_some(focus, |this, focus| this.track_focus(focus))
        .tab_index(0)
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
        .child(label)
}

/// `UnsavedBar`: `flex flex-wrap items-center gap-2 rounded-lg border border-warn/45
/// bg-panel px-3 py-2 text-[12px]`. Save has the focus when it appears.
pub fn unsaved_bar(
    noun: &str,
    save_focus: &FocusHandle,
    t: &Tokens,
    on_choice: impl Fn(Choice, &mut Window, &mut App) + 'static,
) -> Div {
    let on_choice = Rc::new(on_choice);
    let choose = |choice: Choice| {
        let on_choice = on_choice.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| on_choice(choice, window, cx)
    };
    div()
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

/// What is dragged while the skip list is made taller.
pub struct SkipResize;

impl Render for SkipResize {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The corner grip of a `resize-y` text area: three faint dots in the bottom-right
/// corner, dragged up and down.
pub fn resize_grip(t: &Tokens) -> impl IntoElement {
    let dot = |right: f32, bottom: f32| {
        div()
            .absolute()
            .right(px(right))
            .bottom(px(bottom))
            .size(px(2.))
            .bg(t.faint)
    };
    div()
        .id("settings-skip-grip")
        .absolute()
        .right_0()
        .bottom_0()
        .size(px(12.))
        .cursor_row_resize()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_drag(SkipResize, |_, _, _, cx| cx.new(|_| SkipResize))
        .child(dot(3., 3.))
        .child(dot(6., 3.))
        .child(dot(3., 6.))
}
