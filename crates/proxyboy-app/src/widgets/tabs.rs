//! `Tabs` of `src/components/ui.tsx`. `Underline` is the row of an inspector's main
//! tabs; `Plain` the smaller mono row of what a tab holds (headers, body, raw).
//!
//! With `arrows` (the TSX's `panelId`) the row is one tab stop, the chosen tab, and the
//! left and right arrows move the choice and the focus along the row, wrapping.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, ElementId, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Role,
    SharedString, StyleRefinement, Window,
};
use gpui_component::StyledExt as _;

use super::{focus_ring, reveal::reveal};
use crate::assets;
use crate::theme::ActiveTokens as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsVariant {
    Underline,
    #[default]
    Plain,
}

type OnChange<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Tabs<T: Clone + PartialEq + 'static> {
    id: ElementId,
    tabs: Vec<(T, SharedString)>,
    value: T,
    variant: TabsVariant,
    arrows: bool,
    label: Option<SharedString>,
    on_change: Option<OnChange<T>>,
    style: StyleRefinement,
}

pub fn tabs<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    tabs: Vec<(T, SharedString)>,
    value: T,
) -> Tabs<T> {
    Tabs {
        id: id.into(),
        tabs,
        value,
        variant: TabsVariant::default(),
        arrows: false,
        label: None,
        on_change: None,
        style: StyleRefinement::default(),
    }
}

impl<T: Clone + PartialEq + 'static> Tabs<T> {
    pub fn variant(mut self, variant: TabsVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Left and right arrow navigation (the TSX's `panelId`).
    /// What this row selects, for assistive technology (`aria-label` of the tablist).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn arrows(mut self, arrows: bool) -> Self {
        self.arrows = arrows;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&T, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl<T: Clone + PartialEq + 'static> Styled for Tabs<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The tab after (or before) `at` among `count`, wrapping.
fn step(at: usize, count: usize, forward: bool) -> usize {
    if forward {
        (at + 1) % count
    } else {
        (at + count - 1) % count
    }
}

impl<T: Clone + PartialEq + 'static> RenderOnce for Tabs<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let underline = self.variant == TabsVariant::Underline;
        let at = self.tabs.iter().position(|(id, _)| *id == self.value);
        // One focus handle per tab, kept across renders, so the arrows can move focus.
        let key: SharedString = format!("tabs-focus-{:?}", self.id).into();
        let handles: Rc<Vec<FocusHandle>> = Rc::new(
            (0..self.tabs.len())
                .map(|i| {
                    window
                        .use_keyed_state((key.clone(), i), cx, |_, cx| cx.focus_handle())
                        .read(cx)
                        .clone()
                })
                .collect(),
        );
        let ids: Rc<Vec<T>> = Rc::new(self.tabs.iter().map(|(id, _)| id.clone()).collect());
        let on_change = self.on_change.clone();
        let arrows = self.arrows;

        div()
            .id(self.id.clone())
            .role(Role::TabList)
            .when_some(self.label.clone(), |this, label| this.aria_label(label))
            .flex()
            .items_center()
            .map(|this| {
                if underline {
                    // `gap-[18px] text-[12px]`
                    this.gap(px(18.)).text_size(px(12.))
                } else {
                    // `gap-3.5 font-mono text-[11px]`
                    this.gap(px(14.))
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                }
            })
            .when(arrows && !ids.is_empty(), |this| {
                let handles = handles.clone();
                let ids = ids.clone();
                let on_change = on_change.clone();
                this.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    if key != "right" && key != "left" {
                        return;
                    }
                    cx.stop_propagation();
                    let from = at.unwrap_or(0);
                    let next = step(from, ids.len(), key == "right");
                    if let Some(handler) = &on_change {
                        handler(&ids[next], window, cx);
                    }
                    window.focus(&handles[next], cx);
                })
            })
            .refine_style(&self.style)
            .children(self.tabs.into_iter().enumerate().map(|(i, (id, label))| {
                let on = at == Some(i);
                let on_change = on_change.clone();
                // `tabIndex={on ? 0 : -1}` with arrows, else every tab is a stop. gpui
                // reads it from the handle the element tracks.
                let focus = handles[i].clone().tab_stop(!arrows || on);
                // `whitespace-nowrap`; underline `h-[34px] border-b-2`, `border-signal-dot`
                // on the chosen tab; chosen `font-semibold text-fg`, else `text-faint
                // hover:text-fg`.
                let selector = format!("tab-{label}");
                let tab = div()
                    .id(i)
                    .debug_selector(move || selector)
                    .role(Role::Tab)
                    .aria_selected(on)
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .track_focus(&focus)
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .when(underline, |this| {
                        this.h(px(34.)).border_b_2().border_color(if on {
                            t.signal_dot
                        } else {
                            gpui::transparent_black()
                        })
                    })
                    .map(|this| {
                        if on {
                            this.font_weight(FontWeight::SEMIBOLD).text_color(t.fg)
                        } else {
                            this.text_color(t.faint).hover(|s| s.text_color(t.fg))
                        }
                    })
                    .when_some(on_change, |this, handler| {
                        this.on_click(move |_, window, cx| handler(&id, window, cx))
                    })
                    .child(label);
                reveal(&focus, tab)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn arrows_wrap_around_the_row() {
        assert_eq!(step(0, 3, true), 1);
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(0, 3, false), 2);
        assert_eq!(step(1, 3, false), 0);
    }
}
