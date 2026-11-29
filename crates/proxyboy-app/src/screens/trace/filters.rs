//! `TraceFilters` of `src/features/trace/TraceFilters.tsx`: the LEVEL and TAG chips, then
//! the text filter, which ⌘F and `trace <text>` reach (`UiEvent::FocusFilterText` and
//! `Ui.trace_filter.text`). Esc in the field clears the text and stays there (App.tsx
//! `useGlobalShortcuts`, the `filter-text` step of the Esc chain on Trace).

use gpui::{
    div, prelude::*, px, App, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    MouseButton, Role, SharedString, Subscription, Toggled, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use proxyboy_core::TraceLevel;

use super::rows::{
    level_lit, line_order, offered_tags, seen_tags, toggle_level, toggle_tag, LEVELS,
};
use crate::actions::Back;
use crate::assets;
use crate::model::flows::Flows;
use crate::model::ui::{Ui, UiEvent, View};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::caption::caption;
use crate::widgets::filter_chip::filter_chip;
use crate::widgets::kbd::kbd;
use crate::widgets::level_badge::{level_color, level_name};
use crate::widgets::reveal::reveal;
use crate::widgets::reveal::stop;
use crate::widgets::tooltip::tooltip;
use crate::widgets::{focus_ring, icon};

pub struct TraceFilters {
    ui: Entity<Ui>,
    flows: Entity<Flows>,
    /// Where the focus goes when the clear button takes the text away under it.
    back_focus: FocusHandle,
    text: Entity<InputState>,
    /// `useSeenTags`, and the `trace_version` it was computed for.
    seen: Vec<String>,
    seen_version: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl TraceFilters {
    pub fn new(
        ui: Entity<Ui>,
        flows: Entity<Flows>,
        back_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = ui.read(cx).trace_filter.text.clone();
        let text = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("find");
            state.set_value(value, window, cx);
            state
        });
        let text_focus = text.focus_handle(cx);
        let _subscriptions = vec![
            cx.observe_in(&ui, window, |this, _, window, cx| {
                this.sync(window, cx);
                cx.notify();
            }),
            cx.observe(&flows, |_, _, cx| cx.notify()),
            cx.subscribe_in(&ui, window, |this, ui, event: &UiEvent, window, cx| {
                let UiEvent::FocusFilterText = event;
                // On capture the field is the find row's.
                if ui.read(cx).view == View::Trace {
                    this.focus_text(window, cx);
                }
            }),
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = text.read(cx).value().to_string();
                    if this.ui.read(cx).trace_filter.text != value {
                        this.ui.update(cx, |ui, cx| {
                            ui.set_trace_filter(|filter| filter.text = value, cx)
                        });
                    }
                }
            }),
            // `focus-within:border-wire`
            cx.on_focus(&text_focus, window, |_, _, cx| cx.notify()),
            cx.on_blur(&text_focus, window, |_, _, cx| cx.notify()),
        ];
        Self {
            ui,
            flows,
            back_focus,
            text,
            seen: Vec::new(),
            seen_version: None,
            _subscriptions,
        }
    }

    /// `document.getElementById('filter-text')?.focus()`.
    pub fn focus_text(&self, window: &mut Window, cx: &mut App) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// The field shows the store's text, whoever set it (`trace <text>`, Esc).
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.ui.read(cx).trace_filter.text.clone();
        if self.text.read(cx).value().as_ref() != value {
            self.text
                .update(cx, |text, cx| text.set_value(value, window, cx));
        }
    }

    /// Esc in the field: the text goes, the focus stays. Elsewhere Esc goes on.
    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        let in_field = self.text.focus_handle(cx).is_focused(window);
        let ui = self.ui.read(cx);
        if !in_field || ui.dialog.is_some() || ui.command_open {
            cx.propagate();
            return;
        }
        self.ui.update(cx, |ui, cx| {
            ui.set_trace_filter(|filter| filter.text.clear(), cx)
        });
    }

    fn refresh_seen(&mut self, cx: &App) {
        let flows = self.flows.read(cx);
        if self.seen_version != Some(flows.trace_version) {
            self.seen_version = Some(flows.trace_version);
            self.seen = seen_tags(flows, &line_order(&flows.trace_lines));
        }
    }
}

/// `LevelChip`: a level is shown while its chip is lit.
fn level_chip(
    level: TraceLevel,
    lit: bool,
    t: &Tokens,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let name = level_name(level);
    let title = if lit {
        format!("Hide {name} lines")
    } else {
        format!("Show {name} lines")
    };
    let faint_hover = t.muted;
    let lit_hover = t.raised_hover;
    // `h-6 shrink-0 rounded-[4px] border border-strong px-[9px] font-mono text-[11px]
    // whitespace-nowrap`; lit `bg-raised font-semibold hover:bg-raised-hover` in the
    // level's colour, else `text-faint hover:text-muted`.
    stop(
        div()
            .id(SharedString::from(format!("trace-level-{name}")))
            .role(Role::Button)
            .aria_toggled(if lit { Toggled::True } else { Toggled::False })
            .flex()
            .flex_none()
            .items_center()
            .h(px(24.))
            .rounded(px(4.))
            .border_1()
            .border_color(t.strong)
            .px(px(9.))
            .font_family(assets::MONO)
            .text_size(px(11.))
            .whitespace_nowrap()
            .map(|this| {
                if lit {
                    this.bg(t.raised)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(level_color(level, t))
                        .hover(move |s| s.bg(lit_hover))
                } else {
                    this.text_color(t.faint)
                        .hover(move |s| s.text_color(faint_hover))
                }
            })
            .focus_visible(|s| s.shadow(focus_ring(t)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, _, cx| on_click(cx))
            .tooltip(tooltip(title))
            .child(name),
    )
}

impl Render for TraceFilters {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_seen(cx);
        let t = cx.tokens().clone();
        let filter = self.ui.read(cx).trace_filter.clone();
        let tags = offered_tags(&self.seen, &filter.tags);
        let has_text = !filter.text.is_empty();
        let focused = self.text.focus_handle(cx).is_focused(window);
        let ui = self.ui.clone();

        let levels = LEVELS.into_iter().map(|level| {
            let ui = ui.clone();
            level_chip(level, level_lit(&filter.levels, level), &t, move |cx| {
                ui.update(cx, |ui, cx| {
                    let levels = toggle_level(&ui.trace_filter.levels, level);
                    ui.set_trace_filter(|filter| filter.levels = levels, cx)
                })
            })
        });
        let all = {
            let ui = ui.clone();
            filter_chip("trace-tag-all", filter.tags.is_empty(), "all")
                .title("Show the lines of every tag")
                .on_click(move |_, _, cx| {
                    ui.update(cx, |ui, cx| ui.set_trace_filter(|f| f.tags.clear(), cx))
                })
        };
        let tag_chips = tags.into_iter().enumerate().map(|(index, tag)| {
            let ui = ui.clone();
            let active = filter.tags.contains(&tag);
            filter_chip(("trace-tag", index), active, tag.clone()).on_click(move |_, _, cx| {
                ui.update(cx, |ui, cx| {
                    let tags = toggle_tag(&ui.trace_filter.tags, &tag);
                    ui.set_trace_filter(|filter| filter.tags = tags, cx)
                })
            })
        });

        let end = if has_text {
            let ui = ui.clone();
            let back_focus = self.back_focus.clone();
            // `shrink-0 text-faint hover:text-fg`, `<X size={12} />`
            stop(
                div()
                    .id("trace-filter-clear")
                    .role(Role::Button)
                    .aria_label("Clear the text filter")
                    .group("trace-filter-clear")
                    .flex_none()
                    .focus_visible(|s| s.shadow(focus_ring(&t)))
                    .tooltip(tooltip("Clear (esc)"))
                    .on_click(move |_, window, cx| {
                        ui.update(cx, |ui, cx| ui.set_trace_filter(|f| f.text.clear(), cx));
                        // The button goes with the text; the focus does not stay on nothing.
                        window.focus(&back_focus, cx);
                    })
                    .child(
                        icon("x", px(12.), t.faint)
                            .group_hover("trace-filter-clear", |s| s.text_color(t.fg)),
                    ),
            )
            .into_any_element()
        } else {
            kbd("⌘F").bare().into_any_element()
        };

        let field = {
            let input = Input::new(&self.text)
                .appearance(false)
                .bordered(false)
                .aria_label("Find text in the lines and flows")
                .p(px(0.))
                .font_family(assets::MONO)
                .text_size(px(11.))
                .text_color(t.fg);
            reveal(&self.text.focus_handle(cx), Styled::h(input, px(22.)))
        };

        // `ml-auto flex h-6 w-[220px] max-w-full min-w-[140px] items-center gap-1.5
        // rounded-[5px] border px-2 focus-within:border-wire`; with text `border-strong
        // bg-field text-muted`, else `border-line text-faint`.
        let field_box = div()
            .id("trace-filter")
            .key_context("TraceFilter")
            .on_action(cx.listener(Self::back))
            .ml_auto()
            .flex()
            .flex_none()
            .h(px(24.))
            .w(px(220.))
            .max_w_full()
            .min_w(px(140.))
            .items_center()
            .gap(px(6.))
            .rounded(px(5.))
            .border_1()
            .px(px(8.))
            .map(|this| {
                if has_text {
                    this.border_color(t.strong).bg(t.field)
                } else {
                    this.border_color(t.line)
                }
            })
            .when(focused, |this| this.border_color(t.wire))
            .child(icon(
                "search",
                px(12.),
                if has_text { t.muted } else { t.faint },
            ))
            .child(div().flex_1().min_w_0().child(field))
            .child(end);

        // `flex flex-wrap items-center gap-2`; the tag chips are set in mono (`<span
        // className="contents font-mono">`), as is everything else in the row.
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .font_family(assets::MONO)
            .child(caption("Level"))
            .children(levels)
            .child(caption("Tag").ml(px(12.)))
            .child(all)
            .children(tag_chips)
            .child(field_box)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    /// The frame's part of the Esc chain, around the filters.
    struct Probe {
        root: FocusHandle,
        filters: Entity<TraceFilters>,
        window_back: usize,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window Trace")
                .track_focus(&self.root)
                .on_action(cx.listener(|this, _: &Back, _, _| this.window_back += 1))
                .child(self.filters.clone())
        }
    }

    #[gpui::test]
    fn esc_in_the_field_clears_the_text_and_keeps_the_focus(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let ui = cx.new(Ui::new);
        let flows = cx.new(|_| Flows::default());
        ui.update(cx, |ui, cx| ui.set_view(View::Trace, cx));
        let (probe, cx) = cx.add_window_view(|window, cx| {
            let root = cx.focus_handle();
            let filters =
                cx.new(|cx| TraceFilters::new(ui.clone(), flows, root.clone(), window, cx));
            Probe {
                root,
                filters,
                window_back: 0,
            }
        });
        // ⌘F on Trace: the field takes the keyboard.
        ui.update(cx, |ui, cx| ui.focus_filter_text(cx));
        cx.run_until_parked();
        cx.simulate_input("cart");
        cx.run_until_parked();
        assert_eq!(
            ui.read_with(cx, |ui, _| ui.trace_filter.text.clone()),
            "cart"
        );

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(ui.read_with(cx, |ui, _| ui.trace_filter.text.clone()), "");
        let (back, in_field) = probe.update_in(cx, |p, window, cx| {
            let field = p.filters.read(cx).text.focus_handle(cx);
            (p.window_back, field.is_focused(window))
        });
        assert_eq!(back, 0);
        assert!(in_field);

        // `trace <text>` sets the store; the field shows it.
        ui.update(cx, |ui, cx| {
            ui.set_trace_filter(|filter| filter.text = "pay".into(), cx)
        });
        cx.run_until_parked();
        let shown = probe.update_in(cx, |p, _, cx| {
            p.filters.read(cx).text.read(cx).value().to_string()
        });
        assert_eq!(shown, "pay");
    }
}
