//! The Store panel of the Scripting screen: the keys scripts keep in `reroute.store`,
//! shown in the rail in place of the reference. New in 0.1.1; there is no TSX original.
//! The terminal UI's panel shows the same, from the same `store_parts`.
//!
//! The panel reads the store again when it changes (the bridge's `StoreChanges`), at most
//! every `RELOAD_EVERY` while scripts write fast, and every `TICK` so the times and the
//! keys that expired stay true. A selected key's value is edited below the table: JSON,
//! saved with ⌘S, the store's refusal shown under the editor.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Context, Entity, FontWeight, Pixels,
    ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, Window,
};
use gpui_component::scroll::ScrollableElement as _;
use reroute_core::KvEntry;

use crate::actions::Save;
use crate::assets;
use crate::bridge;
use crate::commands;
use crate::model::store;
use crate::model::ui::Ui;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::code_view::{CodeView, CodeViewEvent, CodeViewOptions};
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::card::card;
use crate::widgets::kbd::kbd;
use reroute_logic::format::BodyLanguage;
use reroute_logic::store_parts::{
    edit_text, expires_in, key_count, parse_value, short_value, updated_ago, VALUE_CHARS,
};

/// The empty panel.
pub const EMPTY: &str = "Nothing stored yet. Scripts write here with reroute.store.set(…).";

const ROW_HEIGHT: Pixels = px(26.);
/// Rows shown before the table scrolls.
const ROWS_SHOWN: usize = 10;
/// How often a store that keeps changing is read again.
const RELOAD_EVERY: Duration = Duration::from_millis(250);
/// The times are in minutes; this keeps them, and the keys that expired, true.
const TICK: Duration = Duration::from_secs(15);
/// The value editor's height.
const EDITOR_HEIGHT: Pixels = px(150.);

/// Milliseconds since the Unix epoch, as the store's times are.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// A key as the table lists it, its value's line worked out once per read.
struct Row {
    entry: KvEntry,
    line: SharedString,
}

/// The selected key and its editor, made again for another key, so the undo history
/// does not carry over.
struct Selected {
    key: String,
    code: Entity<CodeView>,
    /// The text the editor was given or last saved; the editor is "unsaved" when its text
    /// differs.
    saved_text: String,
    text: String,
    /// Why the last save did not happen.
    error: Option<String>,
    _subscription: Subscription,
}

pub struct StorePanel {
    ui: Entity<Ui>,
    rows: Vec<Row>,
    selected: Option<Selected>,
    scroll: UniformListScrollHandle,
    /// When the store was last read, on the executor's clock.
    read_at: Option<Instant>,
    reload: Option<Task<()>>,
    _tick: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl StorePanel {
    pub fn new(ui: Entity<Ui>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![cx.observe_in(&ui, window, |this, _, window, cx| {
            this.ui_changed(window, cx)
        })];
        if let Some(changes) = store::signal(cx) {
            subscriptions.push(cx.observe_in(&changes, window, |this, _, window, cx| {
                this.store_changed(window, cx)
            }));
        }
        let _tick = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let alive = this.update_in(cx, |this, window, cx| {
                if this.open(cx) {
                    this.read(window, cx);
                }
            });
            if alive.is_err() {
                break;
            }
        });
        let mut this = Self {
            ui,
            rows: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            read_at: None,
            reload: None,
            _tick,
            _subscriptions: subscriptions,
        };
        this.ui_changed(window, cx);
        this
    }

    fn open(&self, cx: &App) -> bool {
        self.ui.read(cx).store_open
    }

    /// How many keys the store holds, as last read.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[cfg(test)]
    pub fn selected_key(&self) -> Option<&str> {
        self.selected.as_ref().map(|selected| selected.key.as_str())
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<String> {
        self.selected
            .as_ref()
            .and_then(|selected| selected.error.clone())
    }

    /// Opened: read the store, and take the key the command bar asked for.
    fn ui_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open(cx) {
            return;
        }
        if self.read_at.is_none() {
            self.read(window, cx);
        }
        if self.ui.read(cx).store_request.is_some() {
            let key = self.ui.update(cx, |ui, cx| ui.take_store_request(cx));
            if let Some(key) = key {
                // Fresh, so a key a script has just written is there.
                self.read(window, cx);
                self.select(&key, window, cx);
                if let Some(index) = self.index_of(&key) {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Center);
                }
            }
        }
    }

    /// The store changed: read it now, or once `RELOAD_EVERY` has passed since the last
    /// read. Closed, it is read when it opens.
    fn store_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open(cx) {
            self.read_at = None;
            return;
        }
        if self.reload.is_some() {
            return;
        }
        let now = cx.background_executor().now();
        let wait = self.read_at.map_or(Duration::ZERO, |at| {
            (at + RELOAD_EVERY).saturating_duration_since(now)
        });
        if wait.is_zero() {
            self.read(window, cx);
            return;
        }
        self.reload = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reload = None;
                this.read(window, cx);
            });
        }));
    }

    /// Reads the store. The selected key's editor follows its value unless it holds
    /// edits; a key that went is no longer selected, unless it holds edits, which Save
    /// would put back.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_at = Some(cx.background_executor().now());
        let entries = bridge::host(cx).kv_entries();
        self.rows = entries
            .into_iter()
            .map(|entry| Row {
                line: short_value(&entry.value, VALUE_CHARS).into(),
                entry,
            })
            .collect();
        if let Some(selected) = &self.selected {
            let unsaved = selected.text != selected.saved_text;
            match self.index_of(&selected.key) {
                Some(index) if !unsaved => {
                    let text = edit_text(&self.rows[index].entry.value);
                    if let Some(selected) = self.selected.as_mut() {
                        if text != selected.saved_text {
                            selected.saved_text = text.clone();
                            selected.text = text.clone();
                            selected.code.update(cx, |code, cx| {
                                code.set_content(&text, BodyLanguage::Json, window, cx)
                            });
                        }
                    }
                }
                None if !unsaved => self.selected = None,
                _ => {}
            }
        }
        cx.notify();
    }

    fn index_of(&self, key: &str) -> Option<usize> {
        self.rows
            .binary_search_by(|row| row.entry.key.as_str().cmp(key))
            .ok()
    }

    /// Selects a key and puts its value in the editor. Selecting the one selected leaves
    /// its edits alone.
    fn select(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let Some(index) = self.index_of(key) else {
            return;
        };
        let text = edit_text(&self.rows[index].entry.value);
        let code = cx.new(|cx| {
            CodeView::new(
                CodeViewOptions {
                    language: BodyLanguage::Json,
                    editable: true,
                    wrap: true,
                    owns_find: false,
                    passes_escape: false,
                },
                window,
                cx,
            )
        });
        code.update(cx, |code, cx| {
            code.set_content(&text, BodyLanguage::Json, window, cx)
        });
        let _subscription = cx.subscribe(&code, |this, _, event: &CodeViewEvent, cx| {
            let CodeViewEvent::Changed(text) = event;
            if let Some(selected) = this.selected.as_mut() {
                selected.text = text.clone();
                selected.error = None;
                cx.notify();
            }
        });
        self.selected = Some(Selected {
            key: key.to_string(),
            code,
            saved_text: text.clone(),
            text,
            error: None,
            _subscription,
        });
        cx.notify();
    }

    /// Puts the edited value in the store, keeping the key's deadline. What is not JSON,
    /// or what the store refuses, is said under the editor.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selected) = self.selected.as_mut() else {
            return;
        };
        let result = parse_value(&selected.text)
            .and_then(|value| bridge::host(cx).kv_set(&selected.key, value));
        match result {
            Ok(()) => {
                selected.saved_text = selected.text.clone();
                selected.error = None;
                self.read(window, cx);
            }
            Err(error) => {
                selected.error = Some(error);
                cx.notify();
            }
        }
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selected) = self.selected.take() else {
            return;
        };
        bridge::host(cx).kv_delete(&selected.key);
        self.read(window, cx);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        commands::clear_store(&self.ui, cx);
        self.selected = None;
        self.read(window, cx);
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = cx.tokens().clone();
        let now = now_ms();
        let selected = self.selected.as_ref().map(|s| s.key.as_str());
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?;
                let key = row.entry.key.clone();
                let chosen = selected == Some(key.as_str());
                Some(
                    columns(
                        div()
                            .id(("store-row", index))
                            .debug_selector(move || format!("store-row-{index}"))
                            // A list's row is as wide as its content unless told.
                            .w_full()
                            .h(ROW_HEIGHT)
                            .border_t_1()
                            .border_color(t.line)
                            .cursor_pointer()
                            .map(|this| {
                                if chosen {
                                    this.bg(t.select)
                                } else {
                                    this.hover(|s| s.bg(t.hover))
                                }
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select(&key, window, cx)
                            })),
                        div()
                            .text_color(t.fg)
                            .when(chosen, |this| this.font_weight(FontWeight::SEMIBOLD))
                            .child(SharedString::from(row.entry.key.clone())),
                        div().text_color(t.muted).child(row.line.clone()),
                        div()
                            .text_color(t.faint)
                            .child(updated_ago(row.entry.updated, now)),
                        div()
                            .text_color(t.faint)
                            .child(expires_in(row.entry.expires, now)),
                    )
                    .into_any_element(),
                )
            })
            .collect()
    }

    fn editor(&self, selected: &Selected, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let unsaved = selected.text != selected.saved_text;
        // `Card className="overflow-hidden"`, as the script's own editor.
        card(t)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(t.line)
                    .px(px(12.))
                    .py(px(6.))
                    .font_family(assets::MONO)
                    .text_size(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(selected.key.clone())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child(if unsaved { "unsaved" } else { "saved" }),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div().debug_selector(|| "store-delete".into()).child(
                                    button("store-delete")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Xs)
                                        .title("Delete this key")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.delete(window, cx)
                                        }))
                                        .child("Delete"),
                                ),
                            )
                            .child(
                                div().debug_selector(|| "store-save".into()).child(
                                    button("store-save")
                                        .size(ButtonSize::Xs)
                                        .gap(px(6.))
                                        .disabled(!unsaved)
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.save(window, cx)
                                            }),
                                        )
                                        .child("Save")
                                        .child(kbd("⌘S").bare()),
                                ),
                            ),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "store-editor".into())
                    .h(EDITOR_HEIGHT)
                    // ⌘S in the editor saves the value, not the script.
                    .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
                    .child(selected.code.clone()),
            )
            .when_some(selected.error.clone(), |this, error| {
                this.child(
                    div()
                        .debug_selector(|| "store-error".into())
                        .border_t_1()
                        .border_color(t.line)
                        .px(px(12.))
                        .py(px(6.))
                        .text_size(px(11.))
                        .text_color(t.err)
                        .child(error),
                )
            })
            .into_any_element()
    }
}

/// The table's four columns: key, value, updated, expires.
fn columns(
    row: gpui::Stateful<gpui::Div>,
    key: gpui::Div,
    value: gpui::Div,
    updated: gpui::Div,
    expires: gpui::Div,
) -> gpui::Stateful<gpui::Div> {
    let cell = |this: gpui::Div| this.min_w_0().truncate();
    row.flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .child(cell(key).flex_grow(1.).flex_shrink(1.).flex_basis(px(0.)))
        .child(
            cell(value)
                .flex_grow(1.4)
                .flex_shrink(1.)
                .flex_basis(px(0.)),
        )
        .child(cell(updated).flex_none().w(px(76.)))
        .child(cell(expires).flex_none().w(px(64.)))
}

impl Render for StorePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let count = self.rows.len();
        let table = card(&t)
            .overflow_hidden()
            .child(
                // `flex items-center gap-3 border-b border-line px-3 py-2`, as the console.
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .child(caption("Store"))
                    .child(
                        div()
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child(key_count(count)),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .debug_selector(|| "store-clear".into())
                            .child(
                                button("store-clear")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Xs)
                                    .disabled(count == 0)
                                    .title("Delete every key, for every script")
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.clear(window, cx)),
                                    )
                                    .child("Clear all"),
                            ),
                    ),
            )
            .map(|this| {
                if count == 0 {
                    // As the console's empty line.
                    this.child(
                        div()
                            .debug_selector(|| "store-empty".into())
                            .border_t_1()
                            .border_color(t.line)
                            .px(px(14.))
                            .py(px(12.))
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child(EMPTY),
                    )
                } else {
                    let shown = count.min(ROWS_SHOWN) as f32;
                    this.child(columns(
                        div()
                            .id("store-head")
                            .h(px(24.))
                            .border_t_1()
                            .border_color(t.line),
                        div().child(caption("Key")),
                        div().child(caption("Value")),
                        div().child(caption("Updated")),
                        div().child(caption("Expires")),
                    ))
                    .child(
                        div()
                            .font_family(assets::MONO)
                            .text_size(px(12.))
                            .h(ROW_HEIGHT * shown)
                            .child(
                                uniform_list("store-rows", count, cx.processor(Self::render_rows))
                                    .track_scroll(&self.scroll)
                                    .size_full(),
                            )
                            .vertical_scrollbar(&self.scroll),
                    )
                }
            });
        let editor = self
            .selected
            .as_ref()
            .map(|selected| self.editor(selected, &t, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(table)
            .children(editor)
    }
}
