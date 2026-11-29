//! `FindRow` of `src/components/FindRow.tsx`: narrows the flow table by protocol, type
//! and status, and by text in a field of the list or anywhere inside the flows. Shown
//! once asked for (⌘F) or while one of its filters is set; closing it drops those
//! filters. Esc in its text field clears the text and closes it (App.tsx
//! `useGlobalShortcuts`, the `filter-text` step of the Esc chain).
//!
//! The row also keeps the deep search (`useDeepSearch` of derived.ts) alive: React
//! calls that hook once near the root, and the row lives as long as the window.

use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    IntoElement, Role, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::select::{Select, SelectDelegate, SelectEvent, SelectItem as _, SelectState};
use gpui_component::{IndexPath, Sizable as _, Size};

use crate::actions::Back;
use crate::assets;
use crate::model::derived::DeepSearch;
use crate::model::flows::Flows;
use crate::model::ui::{Ui, UiEvent, View};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::checkbox::checkbox;
use crate::widgets::filter_chip::filter_chip;
use crate::widgets::icon_button::icon_button;
use crate::widgets::reveal::stop;
use crate::widgets::reveal::{reveal, Reveal};
use crate::widgets::select::{Options, SelectOption};
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::{focus_ring, icon};
use proxyboy_logic::filters::{
    is_deep_field, ProtocolFilter, TextField, TextOp, DEEP_TEXT_FIELDS, PROTOCOL_FILTERS,
    STATUS_FILTERS, TEXT_FIELDS, TEXT_OPS, TYPE_FILTERS,
};

/// A change to the store, made from a control's handler.
type UiChange = Box<dyn FnOnce(&mut Ui, &mut Context<Ui>)>;

/// The `<optgroup>` of the field menu.
const DEEP_GROUP: &str = "Inside the flows";

/// The field menu: the table's own fields, then the `Inside the flows` group, as the
/// `<select>` with an `<optgroup>` shows them. The group's label is a row that cannot be
/// chosen: the list sizes every section header as the first one, and the first group
/// has no label.
pub struct FieldOptions {
    items: Vec<SelectOption>,
}

/// Where the group's label sits in the list.
const DEEP_GROUP_ROW: usize = TEXT_FIELDS.len();

impl FieldOptions {
    fn new() -> Self {
        let option = |(field, label): &(TextField, &str)| SelectOption::new(field.id(), *label);
        let items = TEXT_FIELDS
            .iter()
            .map(option)
            .chain(std::iter::once(SelectOption::new("", DEEP_GROUP)))
            .chain(DEEP_TEXT_FIELDS.iter().map(option))
            .collect();
        Self { items }
    }
}

impl SelectDelegate for FieldOptions {
    type Item = SelectOption;

    fn items_count(&self, _: usize) -> usize {
        self.items.len()
    }

    fn item(&self, ix: IndexPath) -> Option<&SelectOption> {
        self.items.get(ix.row)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: gpui_component::select::SelectItem<Value = V>,
        V: PartialEq,
    {
        self.items
            .iter()
            .enumerate()
            .position(|(row, item)| row != DEEP_GROUP_ROW && item.value() == value)
            .map(|row| IndexPath::default().row(row))
    }

    fn is_item_enabled(&self, ix: IndexPath, _: &SelectOption, _: &App) -> bool {
        ix.row != DEEP_GROUP_ROW
    }

    fn render_item(
        &self,
        ix: IndexPath,
        item: &SelectOption,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        (ix.row == DEEP_GROUP_ROW).then(|| {
            div()
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.tokens().muted)
                .child(item.label.clone())
                .into_any_element()
        })
    }
}

fn field_of(id: &str) -> Option<TextField> {
    TEXT_FIELDS
        .iter()
        .chain(DEEP_TEXT_FIELDS.iter())
        .map(|(field, _)| *field)
        .find(|field| field.id() == id)
}

fn op_of(id: &str) -> Option<TextOp> {
    TEXT_OPS.iter().map(|(op, _)| *op).find(|op| op.id() == id)
}

/// Header and body searches run in the engine and only know "contains".
fn ops_for(deep: bool) -> Options {
    TEXT_OPS
        .iter()
        .filter(|(op, _)| !deep || matches!(op, TextOp::Contains | TextOp::NotContains))
        .map(|(op, label)| SelectOption::new(op.id(), *label))
        .collect()
}

/// `setField`: a deep field keeps the comparison only when the engine can do it.
pub fn op_for_field(field: TextField, op: TextOp) -> TextOp {
    let keep = !is_deep_field(field) || matches!(op, TextOp::Contains | TextOp::NotContains);
    if keep {
        op
    } else {
        TextOp::Contains
    }
}

fn placeholder(deep: bool) -> &'static str {
    if deep {
        "Text to find in the headers or bodies of every flow"
    } else {
        "Text"
    }
}

/// Whether the row is on screen: asked for, or holding a filter of its own.
pub fn shown(ui: &Ui) -> bool {
    let filter = &ui.filter;
    ui.find_open
        || filter.protocol != ProtocolFilter::All
        || !filter.types.is_empty()
        || !filter.statuses.is_empty()
}

pub struct FindRow {
    ui: Entity<Ui>,
    /// Where the focus goes when the row closes under it (`blur()`).
    back_focus: FocusHandle,
    text: Entity<InputState>,
    field: Entity<SelectState<FieldOptions>>,
    op: Entity<SelectState<Options>>,
    /// Whether `op` holds the deep field's short list.
    op_deep: bool,
    /// Whether the field shows the deep placeholder.
    placeholder_deep: bool,
    _deep_search: Entity<DeepSearch>,
    _subscriptions: Vec<Subscription>,
}

impl FindRow {
    pub fn new(
        ui: Entity<Ui>,
        flows: Entity<Flows>,
        back_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = ui.read(cx).filter.text.clone();
        let deep = is_deep_field(filter.field);
        let text = cx.new(|cx| {
            let mut state = input_state(placeholder(deep), window, cx);
            state.set_value(filter.text.clone(), window, cx);
            state
        });
        let field = cx.new(|cx| {
            let options = FieldOptions::new();
            let index = options.position(&SharedString::from(filter.field.id()));
            SelectState::new(options, index, window, cx)
        });
        let op = cx.new(|cx| {
            crate::widgets::select::select_state(ops_for(deep), filter.op.id(), window, cx)
        });
        let deep_search = cx.new(|cx| DeepSearch::new(ui.clone(), flows, cx));

        let _subscriptions = vec![
            cx.observe_in(&ui, window, |this, ui, window, cx| {
                this.sync(window, cx);
                // A field that leaves the screen takes the keyboard with it (an unmounted
                // input in the web UI): the focus goes back to the window, so Esc and the
                // window's keys keep working.
                let on_screen = {
                    let ui = ui.read(cx);
                    ui.view == View::Capture && shown(ui)
                };
                if !on_screen && this.back_focus.contains_focused(window, cx) {
                    let in_row = this.text.focus_handle(cx).contains_focused(window, cx)
                        || this.field.focus_handle(cx).contains_focused(window, cx)
                        || this.op.focus_handle(cx).contains_focused(window, cx);
                    if in_row {
                        window.focus(&this.back_focus, cx);
                    }
                }
                cx.notify();
            }),
            cx.subscribe_in(&ui, window, |this, ui, event: &UiEvent, window, cx| {
                let UiEvent::FocusFilterText = event;
                let ui = ui.read(cx);
                // On Trace the filter field is that screen's own.
                if ui.view == View::Capture && shown(ui) {
                    this.text.update(cx, |text, cx| text.focus(window, cx));
                }
            }),
            cx.subscribe_in(&text, window, |this, text, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = text.read(cx).value().to_string();
                    this.ui.update(cx, |ui, cx| {
                        ui.set_text_filter(
                            |filter| {
                                filter.text = value;
                                filter.enabled = true;
                            },
                            cx,
                        )
                    });
                }
            }),
            cx.subscribe_in(
                &field,
                window,
                |this, _, event: &SelectEvent<FieldOptions>, _, cx| {
                    let SelectEvent::Confirm(Some(value)) = event else {
                        return;
                    };
                    let Some(field) = field_of(value) else {
                        return;
                    };
                    this.ui.update(cx, |ui, cx| {
                        ui.set_text_filter(
                            |filter| {
                                filter.op = op_for_field(field, filter.op);
                                filter.field = field;
                            },
                            cx,
                        )
                    });
                },
            ),
            cx.subscribe_in(
                &op,
                window,
                |this, _, event: &SelectEvent<Options>, _, cx| {
                    let SelectEvent::Confirm(Some(value)) = event else {
                        return;
                    };
                    if let Some(op) = op_of(value) {
                        this.ui
                            .update(cx, |ui, cx| ui.set_text_filter(|filter| filter.op = op, cx));
                    }
                },
            ),
        ];

        Self {
            ui,
            back_focus,
            text,
            field,
            op,
            op_deep: deep,
            placeholder_deep: deep,
            _deep_search: deep_search,
            _subscriptions,
        }
    }

    /// The controls show the store's filter, whoever set it (the `find` command, Esc).
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let filter = self.ui.read(cx).filter.text.clone();
        let deep = is_deep_field(filter.field);
        if self.text.read(cx).value().as_ref() != filter.text {
            self.text.update(cx, |text, cx| {
                text.set_value(filter.text.clone(), window, cx)
            });
        }
        if self.placeholder_deep != deep {
            self.placeholder_deep = deep;
            self.text.update(cx, |text, cx| {
                text.set_placeholder(placeholder(deep), window, cx)
            });
        }
        let field: SharedString = filter.field.id().into();
        if self.field.read(cx).selected_value() != Some(&field) {
            self.field
                .update(cx, |state, cx| state.set_selected_value(&field, window, cx));
        }
        if self.op_deep != deep {
            self.op_deep = deep;
            self.op
                .update(cx, |state, cx| state.set_items(ops_for(deep), window, cx));
        }
        let op: SharedString = filter.op.id().into();
        if self.op.read(cx).selected_value() != Some(&op) {
            self.op
                .update(cx, |state, cx| state.set_selected_value(&op, window, cx));
        }
    }

    /// Closes the row, and takes the focus out of it when it held it: what is not on
    /// screen cannot keep the keyboard.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.back_focus.contains_focused(window, cx) && !self.back_focus.is_focused(window) {
            window.focus(&self.back_focus, cx);
        }
        self.ui.update(cx, |ui, cx| ui.close_find(cx));
    }

    /// Esc in the text field: the text goes, then the row. Elsewhere in the row Esc goes
    /// on along the chain.
    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        let in_field = self.text.focus_handle(cx).is_focused(window);
        let ui = self.ui.read(cx);
        if !in_field || ui.dialog.is_some() || ui.command_open {
            cx.propagate();
            return;
        }
        self.ui.update(cx, |ui, cx| {
            ui.set_text_filter(|filter| filter.text.clear(), cx)
        });
        self.close(window, cx);
    }
}

/// `mx-0.5 h-3.5 w-px shrink-0 bg-strong`
fn divider(t: &Tokens) -> gpui::Div {
    div()
        .mx(px(2.))
        .h(px(14.))
        .w(px(1.))
        .flex_none()
        .bg(t.strong)
}

/// The `small` select, styled as `widgets::select` styles one over a plain list.
fn small_select<D: SelectDelegate + 'static>(
    state: &Entity<SelectState<D>>,
    t: &Tokens,
    cx: &App,
) -> Reveal<Select<D>>
where
    <D::Item as gpui_component::select::SelectItem>::Value: PartialEq + Clone,
{
    let select = Select::new(state)
        .with_size(Size::Small)
        .h(px(24.))
        .px(px(6.))
        .rounded(px(5.))
        .border_color(t.strong)
        .bg(t.field)
        .text_color(t.fg)
        .font_family(assets::MONO)
        .text_size(px(11.));
    reveal(&state.read(cx).focus_handle(cx), select)
}

impl Render for FindRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.ui.read(cx);
        if !shown(ui) {
            return div().into_any_element();
        }
        let t = cx.tokens().clone();
        let filter = ui.filter.clone();
        let nothing_else = filter.types.is_empty() && filter.statuses.is_empty();
        let deep = is_deep_field(filter.text.field);
        let deep_active = deep && filter.text.enabled && !filter.text.text.trim().is_empty();
        let found = if ui.deep_searching {
            "searching…".to_string()
        } else {
            format!(
                "{} found",
                ui.deep_matches.as_ref().map_or(0, |matches| matches.len())
            )
        };
        let has_text = !filter.text.text.is_empty();
        let this = cx.entity();
        let set = {
            let ui = self.ui.clone();
            move |cx: &mut App, f: UiChange| ui.update(cx, |ui, cx| f(ui, cx))
        };

        let protocols = PROTOCOL_FILTERS.iter().map(|(protocol, label)| {
            let protocol = *protocol;
            let set = set.clone();
            filter_chip(
                SharedString::from(format!("find-protocol-{}", protocol.id())),
                filter.protocol == protocol && (protocol != ProtocolFilter::All || nothing_else),
                *label,
            )
            .on_click(move |_, _, cx| {
                set(cx, Box::new(move |ui, cx| ui.set_protocol(protocol, cx)))
            })
        });
        let types = TYPE_FILTERS.iter().map(|(kind, label)| {
            let kind = *kind;
            let set = set.clone();
            filter_chip(
                SharedString::from(format!("find-type-{}", kind.id())),
                filter.types.contains(&kind),
                *label,
            )
            .on_click(move |_, _, cx| set(cx, Box::new(move |ui, cx| ui.toggle_type(kind, cx))))
        });
        let statuses = STATUS_FILTERS.iter().map(|status| {
            let status = *status;
            let set = set.clone();
            filter_chip(
                SharedString::from(format!("find-status-{}", status.id())),
                filter.statuses.contains(&status),
                status.id(),
            )
            .on_click(move |_, _, cx| set(cx, Box::new(move |ui, cx| ui.toggle_status(status, cx))))
        });

        let suffix = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .when(deep_active, |this| {
                this.child(
                    // `shrink-0 font-mono text-[10px] text-faint`, `role="status"`
                    div()
                        .id("find-found")
                        .role(Role::Status)
                        .flex_none()
                        .font_family(assets::MONO)
                        .text_size(px(10.))
                        .text_color(t.faint)
                        .child(found),
                )
            })
            .when(has_text, |this| {
                let set = set.clone();
                let back_focus = self.back_focus.clone();
                this.child(
                    // `text-faint hover:text-fg`, `<X size={12} />`
                    stop(
                        div()
                            .id("find-clear")
                            .role(Role::Button)
                            .aria_label("Clear the text")
                            .group("find-clear")
                            .flex_none()
                            // A button: a press takes the focus out of the field. It goes
                            // with the text, so the focus ends on the window, as on an
                            // unmounted button.
                            .focus_visible(|s| s.shadow(focus_ring(&t)))
                            .on_click(move |_, window, cx| {
                                set(
                                    cx,
                                    Box::new(|ui, cx| {
                                        ui.set_text_filter(|filter| filter.text.clear(), cx)
                                    }),
                                );
                                window.focus(&back_focus, cx);
                            })
                            .child(
                                icon("x", px(12.), t.faint)
                                    .group_hover("find-clear", |s| s.text_color(t.fg)),
                            ),
                    ),
                )
            });

        let enabled = filter.text.enabled;
        let text_group = div()
            .flex()
            .flex_1()
            .min_w(px(360.))
            .items_center()
            .gap(px(6.))
            .child(divider(&t))
            .child(
                checkbox("find-enabled", enabled)
                    .title("Apply the text filter")
                    .on_change({
                        let set = set.clone();
                        move |enabled, _, cx| {
                            let enabled = *enabled;
                            set(
                                cx,
                                Box::new(move |ui, cx| {
                                    ui.set_text_filter(|filter| filter.enabled = enabled, cx)
                                }),
                            )
                        }
                    }),
            )
            .child(div().w(px(124.)).flex_none().child(
                small_select(&self.field, &t, cx).inner(|s| s.accessibility_label("Where to look")),
            ))
            .child(div().w(px(112.)).flex_none().child(
                small_select(&self.op, &t, cx).inner(|s| s.accessibility_label("How to compare")),
            ))
            .child(
                text_input(&self.text, true, false, cx)
                    .aria_label("Text to find")
                    .inner(|input| input.suffix(suffix))
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                icon_button("find-close", "x", px(13.), "Close find (Esc)")
                    .size(px(24.))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.close(window, cx))
                    }),
            );

        // `flex shrink-0 flex-wrap items-center gap-x-1.5 gap-y-1.5 border-b border-line
        // px-3.5 py-1.5`, `role="search" aria-label="Find flows"`
        div()
            .debug_selector(|| "find-row".into())
            .id("find-row")
            .key_context("FindRow")
            .role(Role::Search)
            .aria_label("Find flows")
            .on_action(cx.listener(Self::back))
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(t.line)
            .px(px(14.))
            .py(px(6.))
            .children(protocols)
            .child(divider(&t))
            .children(types)
            .child(divider(&t))
            .children(statuses)
            .child(text_group)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deep_field_keeps_only_what_the_engine_can_compare() {
        assert_eq!(
            op_for_field(TextField::RequestBody, TextOp::Regex),
            TextOp::Contains
        );
        assert_eq!(
            op_for_field(TextField::RequestBody, TextOp::NotContains),
            TextOp::NotContains
        );
        assert_eq!(op_for_field(TextField::Host, TextOp::Regex), TextOp::Regex);
        let deep: Vec<_> = ops_for(true).into_iter().map(|o| o.label).collect();
        assert_eq!(deep, ["Contains", "Not contains"]);
        assert_eq!(ops_for(false).len(), 6);
    }

    #[test]
    fn every_field_and_op_reads_back_from_its_id() {
        for (field, _) in TEXT_FIELDS.iter().chain(DEEP_TEXT_FIELDS.iter()) {
            assert_eq!(field_of(field.id()), Some(*field));
        }
        for (op, _) in TEXT_OPS {
            assert_eq!(op_of(op.id()), Some(op));
        }
    }

    /// The frame's part of the Esc chain, around the row.
    struct Probe {
        root: FocusHandle,
        row: Entity<FindRow>,
        window_back: usize,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.root)
                .on_action(cx.listener(|this, _: &Back, _, _| this.window_back += 1))
                .child(self.row.clone())
        }
    }

    #[gpui::test]
    fn esc_in_the_field_clears_the_text_and_closes_the_row(cx: &mut gpui::TestAppContext) {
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
        let (probe, cx) = cx.add_window_view(|window, cx| {
            let root = cx.focus_handle();
            let row = cx.new(|cx| FindRow::new(ui.clone(), flows, root.clone(), window, cx));
            Probe {
                root,
                row,
                window_back: 0,
            }
        });
        // ⌘F: the row opens and its field takes the keyboard.
        ui.update(cx, |ui, cx| {
            ui.set_find_open(true, cx);
            ui.focus_filter_text(cx);
        });
        cx.run_until_parked();
        cx.simulate_input("api");
        cx.run_until_parked();
        ui.read_with(cx, |ui, _| {
            assert_eq!(ui.filter.text.text, "api");
            assert!(ui.filter.text.enabled);
        });
        // A status filter set meanwhile goes with the row.
        ui.update(cx, |ui, cx| {
            ui.toggle_status(proxyboy_logic::filters::StatusFilter::S4xx, cx)
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        ui.read_with(cx, |ui, _| {
            assert!(!ui.find_open);
            assert!(ui.filter.statuses.is_empty());
            assert_eq!(ui.filter.text.text, "");
        });
        // One step only: the window did not see that Escape, and the focus is back on it.
        let (back, root_focused) = probe.update_in(cx, |p, window, _| {
            (p.window_back, p.root.is_focused(window))
        });
        assert_eq!(back, 0);
        assert!(root_focused);
        cx.simulate_keystrokes("escape");
        assert_eq!(probe.read_with(cx, |p, _| p.window_back), 1);
    }
}
