//! `RuleList` and `RuleRow` of `src/components/ui.tsx`.
//!
//! `RuleList` is the left column of a tool's screen: its title, the switch for the
//! whole tool, New, one line on what the tool does, then its rules as `RuleRow`s. With
//! the tool switched off the rules dim, since none of them applies.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, FontWeight, MouseButton, Role,
    SharedString, Window,
};

use super::button::{button, OnClick};
use super::kbd::kbd;
use super::switch::switch;
use super::{focus_ring, reveal::stop};
use crate::assets;
use crate::theme::ActiveTokens as _;

type OnToggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct RuleList {
    title: SharedString,
    description: SharedString,
    enabled: bool,
    on_enabled_change: Option<OnToggle>,
    on_new: Option<OnClick>,
    children: Vec<AnyElement>,
}

pub fn rule_list(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    enabled: bool,
) -> RuleList {
    RuleList {
        title: title.into(),
        description: description.into(),
        enabled,
        on_enabled_change: None,
        on_new: None,
        children: Vec::new(),
    }
}

impl RuleList {
    pub fn on_enabled_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_enabled_change = Some(Rc::new(handler));
        self
    }

    pub fn on_new(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_new = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for RuleList {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for RuleList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let title = self.title.clone();
        let label = if self.enabled {
            format!("{title}: on. Switch all of them off")
        } else {
            format!("{title}: off. Switch them on")
        };
        let on_enabled_change = self.on_enabled_change.clone();
        let on_new = self.on_new.clone();
        // `<nav aria-label={title}>`: `flex h-full w-[320px] shrink-0 flex-col border-r
        // border-line bg-panel`
        div()
            .id("rule-list")
            .debug_selector(|| "rule-list".into())
            .role(Role::Navigation)
            .aria_label(self.title.clone())
            .flex()
            .flex_col()
            .h_full()
            .w(px(320.))
            .flex_none()
            .border_r_1()
            .border_color(t.line)
            .bg(t.panel)
            .child(
                // `flex items-center gap-2.5 px-4 pt-3.5 pb-2.5`
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(10.))
                    .child(
                        // `min-w-0 flex-1 truncate text-[15px] font-semibold`
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(switch(
                        "rule-list-enabled",
                        self.enabled,
                        label,
                        false,
                        move |on, window, cx| {
                            if let Some(handler) = &on_enabled_change {
                                handler(on, window, cx);
                            }
                        },
                    ))
                    .child(
                        // `h-[26px] gap-[7px] px-[9px]` over the md button
                        button("rule-list-new")
                            .h(px(26.))
                            .gap(px(7.))
                            .px(px(9.))
                            .on_click(move |event, window, cx| {
                                if let Some(handler) = &on_new {
                                    handler(event, window, cx);
                                }
                            })
                            .child("New")
                            .child(kbd("⌘N").bare()),
                    ),
            )
            .child(
                // `px-4 pb-3 text-[12px] text-muted`
                div()
                    .px(px(16.))
                    .pb(px(12.))
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(self.description),
            )
            .child(
                // `min-h-0 flex-1 overflow-y-auto`, `opacity-50` while off
                div()
                    .id("rule-list-rules")
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .when(!self.enabled, |this| this.opacity(0.5))
                    .children(self.children),
            )
    }
}

#[derive(IntoElement)]
pub struct RuleRow {
    id: ElementId,
    label: SharedString,
    on: bool,
    selected: bool,
    matches: SharedString,
    target: SharedString,
    count: Option<AnyElement>,
    on_toggle: Option<OnToggle>,
    on_select: Option<OnClick>,
}

/// `label` names the rule for assistive technology and is the switch's tooltip, e.g.
/// "Mock GET api.example.com/v1/home". `matches` and `target` are the two lines.
pub fn rule_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    selected: bool,
    matches: impl Into<SharedString>,
    target: impl Into<SharedString>,
) -> RuleRow {
    RuleRow {
        id: id.into(),
        label: label.into(),
        on,
        selected,
        matches: matches.into(),
        target: target.into(),
        count: None,
        on_toggle: None,
        on_select: None,
    }
}

impl RuleRow {
    /// How often the rule applied among the captured flows, or its state. Shown as "off"
    /// while off. Any element: Exposed ports passes "not open" in err with the reason as
    /// its tooltip; it is drawn in `font-mono text-[11px] text-faint` unless it says
    /// otherwise.
    pub fn count(mut self, count: impl IntoElement) -> Self {
        self.count = Some(count.into_any_element());
        self
    }

    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for RuleRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let on_toggle = self.on_toggle.clone();
        let count: Option<AnyElement> = if self.on {
            self.count
        } else {
            Some("off".into_any_element())
        };
        // `flex items-start gap-2.5 border-t border-line px-4 py-2.5`, `bg-select` when
        // selected, else `hover:bg-hover`.
        div()
            .id(self.id.clone())
            .flex()
            .items_start()
            .gap(px(10.))
            .border_t_1()
            .border_color(t.line)
            .px(px(16.))
            .py(px(10.))
            .map(|this| {
                if self.selected {
                    this.bg(t.select)
                } else {
                    this.hover(|s| s.bg(t.hover))
                }
            })
            .child(
                // `mt-px`
                div().mt(px(1.)).child(switch(
                    (self.id.clone(), "switch"),
                    self.on,
                    self.label,
                    false,
                    move |on, window, cx| {
                        if let Some(handler) = &on_toggle {
                            handler(on, window, cx);
                        }
                    },
                )),
            )
            .child(stop(
                // `flex min-w-0 flex-1 flex-col gap-[3px] text-left font-mono text-[12px]`
                div()
                    .id((self.id.clone(), "select"))
                    .role(Role::Button)
                    // `aria-current` on the chosen rule
                    .aria_selected(self.selected)
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(3.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .when_some(self.on_select, |this, handler| {
                        this.on_click(move |event, window, cx| handler(event, window, cx))
                    })
                    .child(
                        // `w-full truncate`, fg while on else muted, semibold when selected
                        div()
                            .w_full()
                            .truncate()
                            .text_color(if self.on { t.fg } else { t.muted })
                            .when(self.selected, |this| this.font_weight(FontWeight::SEMIBOLD))
                            .child(self.matches),
                    )
                    .child(
                        // `w-full truncate text-muted`, the arrow `mr-1.5 text-faint`
                        div()
                            .flex()
                            .w_full()
                            .min_w_0()
                            .text_color(t.muted)
                            .child(div().flex_none().mr(px(6.)).text_color(t.faint).child("→"))
                            .child(div().min_w_0().truncate().child(self.target)),
                    ),
            ))
            .child(
                // `font-mono text-[11px] text-faint`
                div()
                    .flex_none()
                    .font_family(assets::MONO)
                    .text_size(px(11.))
                    .text_color(t.faint)
                    .children(count),
            )
    }
}
