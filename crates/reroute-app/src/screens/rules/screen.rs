//! `RuleScreen` of `src/features/rules/RuleScreen.tsx`: the list of rules on the left,
//! and for the rule that is selected its title, state and actions over the editor, with
//! a rail beside it. `RuleEditor` holds the state; the tool's own screen supplies the
//! editor's fields as children, and the rail.
//!
//! A tool renders `rule_screen(&editor, props)` from its own view's `render`. What the
//! scaffold keeps of its own (the focus, the name field of `Title`) lives in a keyed state
//! for as long as the screen is rendered, as React keeps it while the component is
//! mounted.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, Context, Entity, EntityId, FocusHandle,
    Focusable as _, FontWeight, Global, HighlightStyle, Role, SharedString, StyledText,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};

use super::editor::RuleEditor;
use super::unsaved_bar::unsaved_bar;
use super::{RuleBase, Run};
use crate::actions::{Back, NewRule, Save};
use crate::assets;
use crate::model::ui::View;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::frame::refocus_when_gone;
use crate::views::status_bar::{hint, status_bar};
use crate::widgets::button::{button, ButtonVariant};
use crate::widgets::focus_ring;
use crate::widgets::kbd::kbd;
use crate::widgets::live_chip::live_chip;
use crate::widgets::reveal::reveal_scope;
use crate::widgets::reveal::stop;
use crate::widgets::rule_list::{rule_list, rule_row};
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use reroute_logic::tools::has_name;

/// A rule's two lines in the list: what it matches, and what it does with it. `state`
/// replaces the count at the right of a rule that is on, where a number says too little
/// (an exposed port that could not open).
pub struct RowLines {
    pub matches: SharedString,
    pub target: SharedString,
    pub state: Option<AnyElement>,
}

/// A rule's lines in the list.
pub type RowFn<T> = Rc<dyn Fn(&T, &App) -> RowLines>;
/// The editor's title of a rule, as runs.
pub type HeadingFn<T> = Rc<dyn Fn(&T, &Tokens) -> Vec<Run>>;
/// The chip beside the title, from the rule and its count.
pub type ChipFn<T> = Rc<dyn Fn(&T, usize, &App) -> AnyElement>;

/// What a tool says about itself on its screen (the props of RuleScreen.tsx).
pub struct RuleScreenProps<T> {
    /// The screen's title: "Mocks".
    pub title: &'static str,
    /// One line on what the tool does, under the title.
    pub description: &'static str,
    /// What one rule is called: "mock", "redirect", "script".
    pub noun: &'static str,
    /// The command that makes one, shown when the list is empty:
    /// `mock <url> → <file | folder>`.
    pub command: &'static str,
    /// What the count beside the title counts: "answered", "sent", "runs".
    pub counted: &'static str,
    pub row: RowFn<T>,
    /// The editor's title for a rule without a name: what it matches. A named rule shows
    /// its name before it.
    pub heading: HeadingFn<T>,
    /// Replaces the chip beside the title for a saved rule, where its state is more than
    /// on or off. Gets the rule and its count.
    pub chip: Option<ChipFn<T>>,
    /// How wide the rail may get, in pixels; 300 unless said.
    pub rail_width: f32,
}

impl<T> Clone for RuleScreenProps<T> {
    fn clone(&self) -> Self {
        Self {
            row: self.row.clone(),
            heading: self.heading.clone(),
            chip: self.chip.clone(),
            ..*self
        }
    }
}

/// A rule's row: two 12px lines (16.2px each at the frame's 1.35) 3px apart, `py-2.5`
/// and the top border. The new rule's row takes the same.
const ROW_HEIGHT: f32 = 1. + 10. + 16.2 + 3. + 16.2 + 10.;

/// What the scaffold keeps while it is on screen.
struct ScreenState<T: RuleBase> {
    editor: Entity<RuleEditor<T>>,
    /// The screen's own focus, where the focus rests when no field has it, so ⌘N and ⌘S
    /// reach the screen from anywhere on it (React listens on the window).
    focus: FocusHandle,
    /// Save of the unsaved bar, which has the focus when the bar appears.
    save_focus: FocusHandle,
    bar_shown: bool,
    /// `Title`'s field, while the name is being edited.
    name: Entity<InputState>,
    /// The rule whose name is being edited. `Title` is keyed by the rule in React: shown
    /// another rule, the field closes and what was typed is dropped.
    renaming: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// The rule screen on screen: what the frame hands ⌘N, ⌘S and the menu's New Rule and
/// Save to when the focus is outside the screen's element.
#[derive(Default)]
struct ShownScreen(Option<(EntityId, KeyHandler)>);

type KeyHandler = Rc<dyn Fn(Key, &mut App)>;

impl Global for ShownScreen {}

/// The frame's `NewRule`: a rule screen on screen starts a new rule.
pub fn new_rule_from_window(cx: &mut App) {
    from_window(Key::New, cx)
}

/// The frame's `Save`: a rule screen on screen saves its draft.
pub fn save_from_window(cx: &mut App) {
    from_window(Key::Save, cx)
}

fn from_window(pressed: Key, cx: &mut App) {
    let handler = cx
        .try_global::<ShownScreen>()
        .and_then(|screen| screen.0.as_ref().map(|(_, handler)| handler.clone()));
    if let Some(handler) = handler {
        handler(pressed, cx);
    }
}

#[derive(Clone, Copy)]
enum Key {
    New,
    Save,
}

/// ⌘N and ⌘S, wherever the focus is on this screen; not under a dialog or the command bar.
fn key<T: RuleBase>(editor: &Entity<RuleEditor<T>>, key: Key, cx: &mut App) {
    let ui = editor.read(cx).ui().read(cx);
    if ui.dialog.is_some() || ui.command_open {
        return;
    }
    editor.update(cx, |editor, cx| match key {
        Key::Save if editor.dirty(cx) => editor.save(cx).detach(),
        Key::Save => {}
        Key::New => editor.create(cx),
    });
}

impl<T: RuleBase> ScreenState<T> {
    fn new(editor: Entity<RuleEditor<T>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let name = cx.new(|cx| input_state("A name, or empty to show what it matches", window, cx));
        let _subscriptions = vec![
            // What had the focus may go with a change (Save once saved, a deleted rule's
            // row, the unsaved bar): then the screen keeps the keyboard.
            cx.observe_in(&editor, window, |this, _, window, cx| {
                refocus_when_gone(this.focus.clone(), window);
                cx.notify()
            }),
            cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| {
                match event {
                    // Enter or leaving the field keeps the name.
                    InputEvent::PressEnter { .. } | InputEvent::Blur if this.renaming.is_some() => {
                        this.keep(window, cx)
                    }
                    _ => {}
                }
            }),
            // Out of a field with Esc the focus goes to the window; it comes back to the
            // screen, as it would rest on the page in the web UI.
            cx.on_focus_out(&focus, window, |this, _, window, cx| {
                if crate::views::frame::focus_rests_on_frame(window, cx) {
                    window.focus(&this.focus, cx);
                }
            }),
        ];
        // The menu's New Rule and Save, and ⌘N and ⌘S with the focus outside the screen's
        // element, come to this screen through the frame (React listens on the window).
        let shown = cx.entity_id();
        let weak = editor.downgrade();
        cx.set_global(ShownScreen(Some((
            shown,
            Rc::new(move |pressed, cx: &mut App| {
                if let Some(editor) = weak.upgrade() {
                    key(&editor, pressed, cx)
                }
            }),
        ))));
        let mut _subscriptions = _subscriptions;
        _subscriptions.push(cx.on_release(move |_, cx| {
            if cx
                .try_global::<ShownScreen>()
                .is_some_and(|screen| screen.0.as_ref().is_some_and(|(id, _)| *id == shown))
            {
                cx.set_global(ShownScreen(None));
            }
        }));
        window.focus(&focus, cx);
        Self {
            editor,
            focus,
            save_focus: cx.focus_handle(),
            bar_shown: false,
            name,
            renaming: None,
            _subscriptions,
        }
    }

    /// A click on the title turns it into a field holding the name.
    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rule) = self.editor.read(cx).draft() else {
            return;
        };
        let text = if has_name(rule.name()) {
            rule.name().to_string()
        } else {
            String::new()
        };
        self.renaming = Some(rule.id().to_string());
        self.name.update(cx, |name, cx| {
            name.set_value(text, window, cx);
            name.focus(window, cx);
        });
        cx.notify();
    }

    /// Enter, or leaving the field (also by a press elsewhere, which the buttons and rows
    /// keep from moving the focus): the name is kept before what the press does.
    fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.take().is_none() {
            return;
        }
        // No name is saved as "Untitled", as rules always have been.
        let typed = self.name.read(cx).value().trim().to_string();
        let name = if typed.is_empty() {
            "Untitled".to_string()
        } else {
            typed
        };
        self.editor.update(cx, |editor, cx| {
            if editor.draft().is_some_and(|rule| rule.name() != name) {
                editor.edit(|rule| rule.set_name(name), cx);
            }
        });
        // The field goes; the focus goes with it only when the field had it (Enter).
        // Pressed into another field, the focus stays there.
        if self.name.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Escape in the field: the name stays as it was.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

/// One paragraph of runs, each in its own colour.
fn paragraph(runs: Vec<Run>) -> StyledText {
    let mut text = String::new();
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for run in runs {
        let start = text.len();
        text.push_str(&run.text);
        if let Some(color) = run.color {
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    color: Some(color),
                    ..HighlightStyle::default()
                },
            ));
        }
    }
    StyledText::new(text).with_highlights(highlights)
}

/// `rounded-[3px] border border-strong px-2 py-0.5 font-mono text-[11px] text-faint`
pub fn state_label(text: impl Into<SharedString>, t: &Tokens) -> gpui::Div {
    div()
        .flex_none()
        .rounded(px(3.))
        .border_1()
        .border_color(t.strong)
        .px(px(8.))
        .py(px(2.))
        .font_family(assets::MONO)
        .text_size(px(11.))
        .text_color(t.faint)
        .child(text.into())
}

#[derive(IntoElement)]
pub struct RuleScreen<T: RuleBase> {
    editor: Entity<RuleEditor<T>>,
    props: RuleScreenProps<T>,
    status: Option<AnyElement>,
    rail: Option<AnyElement>,
    /// The rail is shown beside "how to start" as well, when there is no rule to edit.
    rail_always: bool,
    children: Vec<AnyElement>,
}

pub fn rule_screen<T: RuleBase>(
    editor: &Entity<RuleEditor<T>>,
    props: RuleScreenProps<T>,
) -> RuleScreen<T> {
    RuleScreen {
        editor: editor.clone(),
        props,
        status: None,
        rail: None,
        rail_always: false,
        children: Vec::new(),
    }
}

impl<T: RuleBase> RuleScreen<T> {
    /// The left of the status bar: "3 mocks on · 66 flows answered locally".
    pub fn status(mut self, status: impl IntoElement) -> Self {
        self.status = Some(status.into_any_element());
        self
    }

    /// The right rail, beside the editor.
    pub fn rail(mut self, rail: impl IntoElement) -> Self {
        self.rail = Some(rail.into_any_element());
        self
    }

    /// Shows the rail without a rule as well (Scripting's Store panel is about no rule).
    pub fn rail_always(mut self, always: bool) -> Self {
        self.rail_always = always;
        self
    }
}

/// The children are the editor: the fields of the draft. They are rendered only while
/// there is a draft.
impl<T: RuleBase> ParentElement for RuleScreen<T> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl<T: RuleBase> RenderOnce for RuleScreen<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens().clone();
        let props = self.props;
        let editor = self.editor.clone();
        let tool = editor.read(cx).spec().tool;
        let state = window.use_keyed_state(
            SharedString::from(format!("rule-screen-{}", tool.name())),
            cx,
            {
                let editor = editor.clone();
                move |window, cx| ScreenState::new(editor, window, cx)
            },
        );

        let (draft, is_new, dirty, pending, enabled, rules, stats, ui, app, scroll) = {
            let e = editor.read(cx);
            (
                e.draft().cloned(),
                e.is_new(),
                e.dirty(cx),
                e.pending(),
                e.tool_enabled(cx),
                Rc::new(e.rules(cx).to_vec()),
                e.stats().clone(),
                e.ui().clone(),
                e.app().clone(),
                e.scroll().clone(),
            )
        };

        // The unsaved bar takes the focus to its Save as it appears. As it goes, the
        // focus it had comes back to the screen, or the keys would reach nothing.
        let (appeared, gone, save_focus, root) = state.update(cx, |state, _| {
            let shown = std::mem::replace(&mut state.bar_shown, pending);
            (
                pending && !shown,
                !pending && shown,
                state.save_focus.clone(),
                state.focus.clone(),
            )
        });
        if appeared {
            window.focus(&save_focus, cx);
        } else if gone {
            refocus_when_gone(root, window);
        }
        let shown_id = draft.as_ref().map(|draft| draft.id().to_string());
        let (focus, save_focus, renaming, name) = state.update(cx, |state, _| {
            // Another rule is shown: its title starts as a title.
            if state.renaming.is_some() && state.renaming != shown_id {
                state.renaming = None;
            }
            (
                state.focus.clone(),
                state.save_focus.clone(),
                state.renaming.is_some(),
                state.name.clone(),
            )
        });

        let counts: Rc<Vec<usize>> = {
            let stats = stats.read(cx);
            Rc::new(
                rules
                    .iter()
                    .map(|rule| stats.stat(rule.id()).count)
                    .collect(),
            )
        };
        let stat_count = draft
            .as_ref()
            .map_or(0, |draft| stats.read(cx).stat(draft.id()).count);
        let shows_new = is_new && draft.is_some();
        let selected = draft
            .as_ref()
            .filter(|_| !is_new)
            .map(|draft| draft.id().to_string());

        // ---- the list
        let list = {
            let (rules, counts, editor, row) = (
                rules.clone(),
                counts.clone(),
                editor.clone(),
                props.row.clone(),
            );
            let noun = props.noun;
            let count = rules.len() + usize::from(shows_new);
            let row_at = move |ix: usize, cx: &mut App, t: &Tokens| -> AnyElement {
                if shows_new && ix == 0 {
                    // `border-t border-line bg-select px-4 py-2.5 font-mono text-[12px]`
                    return div()
                        .size_full()
                        .border_t_1()
                        .border_color(t.line)
                        .bg(t.select)
                        .px(px(16.))
                        .py(px(10.))
                        .font_family(assets::MONO)
                        .text_size(px(12.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("new {noun}")),
                        )
                        .child(div().text_color(t.faint).child("not saved yet"))
                        .into_any_element();
                }
                let at = ix - usize::from(shows_new);
                let rule = &rules[at];
                let lines = row(rule, cx);
                let id = rule.id().to_string();
                let label = format!(
                    "{noun} {}",
                    if has_name(rule.name()) {
                        rule.name()
                    } else {
                        rule.id()
                    }
                );
                let is_selected = selected.as_deref() == Some(rule.id());
                let count = lines
                    .state
                    .unwrap_or_else(|| counts[at].to_string().into_any_element());
                let (toggle, choose) = (editor.clone(), editor.clone());
                let (toggle_id, choose_id) = (id.clone(), id.clone());
                rule_row(
                    SharedString::from(format!("rule-{id}")),
                    label,
                    rule.enabled(),
                    is_selected,
                    lines.matches,
                    lines.target,
                )
                .count(count)
                .on_toggle(move |on, _, cx| {
                    toggle.update(cx, |editor, cx| editor.toggle(&toggle_id, *on, cx))
                })
                .on_select(move |_, _, cx| {
                    choose.update(cx, |editor, cx| editor.select(&choose_id, cx))
                })
                .into_any_element()
            };
            uniform_list("rule-rows", count, move |range, _, cx| {
                let t = cx.tokens().clone();
                range
                    .map(|ix| {
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .h(px(ROW_HEIGHT))
                            .overflow_hidden()
                            .debug_selector(|| format!("rule-row-{ix}"))
                            .child(row_at(ix, cx, &t))
                    })
                    .collect::<Vec<_>>()
            })
            .flex_1()
            .min_h_0()
        };
        let rule_list = rule_list(props.title, props.description, enabled)
            .on_enabled_change({
                let editor = editor.clone();
                move |on, _, cx| editor.update(cx, |editor, cx| editor.set_tool_enabled(*on, cx))
            })
            .on_new({
                let editor = editor.clone();
                move |_, _, cx| editor.update(cx, |editor, cx| editor.create(cx))
            })
            .child(list);

        // ---- the editor, or how to start
        let rail_width = props.rail_width;
        let main = div()
            .id("rule-main")
            .debug_selector(|| "rule-main".into())
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(20.))
            .overflow_y_scroll()
            .px(px(24.))
            .py(px(20.))
            .when(pending, |this| {
                let editor = editor.clone();
                this.child(unsaved_bar(
                    props.noun,
                    &save_focus,
                    &t,
                    move |choice, _, cx| editor.update(cx, |editor, cx| editor.resolve(choice, cx)),
                ))
            })
            .map(|this| match &draft {
                Some(draft) => {
                    let on = draft.enabled() && enabled;
                    let chip = if is_new {
                        state_label("not saved yet", &t).into_any_element()
                    } else if let Some(chip) = &props.chip {
                        chip(draft, stat_count, cx)
                    } else if on {
                        live_chip("rule-state")
                            .small(true)
                            .text(format!("on · {stat_count} {}", props.counted))
                            .into_any_element()
                    } else if draft.enabled() {
                        state_label(format!("off: all {}s are switched off", props.noun), &t)
                            .into_any_element()
                    } else {
                        state_label("off", &t).into_any_element()
                    };
                    let title = if renaming {
                        title_field(&name, &state, &t, cx)
                    } else {
                        title_button(draft, &props.heading, &state, &t)
                    };
                    let header = div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.))
                        .child(title)
                        .child(chip)
                        .when(!is_new, |this| {
                            let editor = editor.clone();
                            this.child(
                                button("rule-duplicate")
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(move |_, _, cx| {
                                        editor.update(cx, |editor, cx| editor.duplicate(cx))
                                    })
                                    .child("Duplicate"),
                            )
                        })
                        .child({
                            let editor = editor.clone();
                            button("rule-remove")
                                .variant(ButtonVariant::Ghost)
                                .on_click(move |_, _, cx| {
                                    editor.update(cx, |editor, cx| editor.remove(cx))
                                })
                                .child(if is_new { "Discard" } else { "Delete" })
                        })
                        .when(dirty, |this| {
                            let editor = editor.clone();
                            this.child(
                                div().debug_selector(|| "rule-save".into()).child(
                                    button("rule-save")
                                        .gap(px(7.))
                                        .on_click(move |_, _, cx| {
                                            editor.update(cx, |editor, cx| editor.save(cx).detach())
                                        })
                                        .child("Save")
                                        .child(kbd("⌘S").bare()),
                                ),
                            )
                        });
                    this.child(header).child(
                        // `flex flex-wrap gap-5`
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(20.))
                            .child(
                                // `flex min-w-0 flex-[999_1_520px] flex-col gap-[18px]`
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_grow(999.)
                                    .flex_shrink(1.)
                                    .flex_basis(px(520.))
                                    .gap(px(18.))
                                    .children(self.children),
                            )
                            .when_some(self.rail, |this, rail| {
                                this.child(rail_column(rail, rail_width))
                            }),
                    )
                }
                None => match self.rail.filter(|_| self.rail_always) {
                    // `flex flex-wrap gap-5`, as beside the editor.
                    Some(rail) => this.child(
                        div()
                            .flex()
                            .flex_1()
                            .flex_wrap()
                            .gap(px(20.))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .flex_grow(999.)
                                    .flex_shrink(1.)
                                    .flex_basis(px(520.))
                                    .child(empty(&props, &editor, &t)),
                            )
                            .child(rail_column(rail, rail_width)),
                    ),
                    None => this.child(empty(&props, &editor, &t)),
                },
            });

        let hints = {
            let (ui, ui2) = (ui.clone(), ui.clone());
            let (new, save) = (editor.clone(), editor.clone());
            vec![
                hint("⌘K", "command", move |_, cx| {
                    ui.update(cx, |ui, cx| ui.set_command_open(true, cx))
                }),
                hint("⌘N", "new", move |_, cx| {
                    new.update(cx, |editor, cx| editor.create(cx))
                }),
                hint("⌘S", "save", move |_, cx| {
                    save.update(cx, |editor, cx| editor.save(cx).detach())
                }),
                hint("esc", "capture", move |_, cx| {
                    ui2.update(cx, |ui, cx| ui.set_view(View::Capture, cx))
                }),
            ]
        };

        let (on_new, on_save) = (editor.clone(), editor.clone());
        div()
            .id("rule-screen")
            .key_context("RuleScreen")
            .track_focus(&focus)
            .on_action(move |_: &NewRule, _, cx| key(&on_new, Key::New, cx))
            .on_action(move |_: &Save, _, cx| key(&on_save, Key::Save, cx))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(rule_list)
                    .child(reveal_scope("rule-main-reveal", &scroll, main)),
            )
            .child(status_bar(&ui, &app).hints(hints).children(self.status))
    }
}

/// The rail beside the editor: `flex min-w-0 flex-1 flex-col gap-2`, basis railWidth -
/// 60, at most railWidth.
fn rail_column(rail: AnyElement, rail_width: f32) -> impl IntoElement {
    div()
        .debug_selector(|| "rule-rail".into())
        .flex()
        .flex_col()
        .min_w_0()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(rail_width - 60.))
        .max_w(px(rail_width))
        .gap(px(8.))
        .child(rail)
}

/// `Title`: the rule's name as its title. A click turns it into a field.
fn title_button<T: RuleBase>(
    rule: &T,
    heading: &HeadingFn<T>,
    state: &Entity<ScreenState<T>>,
    t: &Tokens,
) -> AnyElement {
    let mut runs = Vec::new();
    if has_name(rule.name()) {
        runs.push(Run::plain(format!("{} ", rule.name().trim())));
        runs.push(Run::colored("on", t.muted));
        runs.push(Run::plain(" "));
    }
    runs.extend(heading(rule, t));
    let state = state.clone();
    let (strong, ring) = (t.strong, focus_ring(t));
    // `<h2 className="min-w-0 flex-[1_1_320px] font-mono text-[17px] font-medium
    // [overflow-wrap:anywhere]">`, the button `text-left hover:underline
    // hover:decoration-strong hover:underline-offset-4`
    div()
        .min_w_0()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(320.))
        .font_family(assets::MONO)
        .text_size(px(17.))
        .font_weight(FontWeight::MEDIUM)
        .child(stop(
            div()
                .id("rule-title")
                .debug_selector(|| "rule-title".into())
                .role(Role::Button)
                .focus_visible(move |s| s.shadow(ring))
                .hover(move |s| s.underline().text_decoration_color(strong))
                .tooltip(tooltip("Click to name this rule"))
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .on_click(move |_, window, cx| {
                    state.update(cx, |state, cx| state.rename(window, cx))
                })
                .child(paragraph(runs)),
        ))
        .into_any_element()
}

/// The field the title turns into: Enter or leaving it keeps the name, Escape does not.
fn title_field<T: RuleBase>(
    name: &Entity<InputState>,
    state: &Entity<ScreenState<T>>,
    t: &Tokens,
    cx: &App,
) -> AnyElement {
    let state = state.clone();
    // `h-[30px] min-w-0 flex-[1_1_320px] rounded-[5px] border border-wire bg-field px-2.5
    // font-mono text-[15px] text-fg`
    div()
        .min_w_0()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(320.))
        .on_action({
            let state = state.clone();
            move |_: &Back, window, cx| state.update(cx, |state, cx| state.cancel(window, cx))
        })
        .on_mouse_down_out(move |_, window, cx| {
            state.update(cx, |state, cx| state.keep(window, cx))
        })
        .child(
            text_input(name, false, false, cx)
                .border_color(t.wire)
                .text_size(px(15.)),
        )
        .into_any_element()
}

/// No rule yet: what the tool does and how to make one.
fn empty<T: RuleBase>(
    props: &RuleScreenProps<T>,
    editor: &Entity<RuleEditor<T>>,
    t: &Tokens,
) -> AnyElement {
    let editor = editor.clone();
    // `flex flex-1 flex-col items-center justify-center gap-3 text-center text-muted`
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .text_center()
        .text_color(t.muted)
        .child(div().max_w(px(420.)).child(props.description))
        .child(
            div()
                .font_family(assets::MONO)
                .text_size(px(12.))
                .text_color(t.faint)
                .child(paragraph(vec![
                    Run::plain("Type "),
                    Run::colored(props.command, t.fg),
                    Run::plain(" in the command bar, or"),
                ])),
        )
        .child(
            button("rule-new")
                .gap(px(7.))
                .on_click(move |_, _, cx| editor.update(cx, |editor, cx| editor.create(cx)))
                .child(format!("New {}", props.noun))
                .child(kbd("⌘N").bare()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Stores;
    use crate::screens::rules::editor::tests::{redirect, save_through, stores};
    use crate::screens::rules::matcher_fields::matcher_fields;
    use crate::screens::rules::specs;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
    use reroute_core::rules::RedirectRule;

    /// The frame's part: the `Window` context and its focus, and the screen in it.
    struct Harness {
        editor: Entity<RuleEditor<RedirectRule>>,
        frame: FocusHandle,
        /// A button of the top bar, outside the screen.
        top_bar: FocusHandle,
        shown: bool,
    }

    fn props() -> RuleScreenProps<RedirectRule> {
        RuleScreenProps {
            title: "Redirects",
            description: "Matching requests go to a different server. The app never knows.",
            noun: "redirect",
            command: "redirect <url> → <host>",
            counted: "sent",
            row: Rc::new(|rule, _| RowLines {
                matches: rule.matcher.url.clone().into(),
                target: rule.to_host.clone().into(),
                state: None,
            }),
            heading: Rc::new(|rule, _| vec![Run::plain(rule.matcher.url.clone())]),
            chip: None,
            rail_width: 300.,
        }
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let has_draft = self.editor.read(cx).draft().is_some();
            div()
                .key_context("Window")
                .track_focus(&self.frame)
                // As `views/frame.rs` does.
                .on_action(|_: &NewRule, _, cx| new_rule_from_window(cx))
                .on_action(|_: &Save, _, cx| save_from_window(cx))
                .size_full()
                .flex()
                .flex_col()
                .child(div().track_focus(&self.top_bar).h(px(20.)).child("top bar"))
                .when(self.shown, |this| {
                    this.child(rule_screen(&self.editor, props()).when(has_draft, |this| {
                        this.child(matcher_fields(
                            "matcher",
                            &self.editor,
                            |rule| &rule.matcher,
                            |rule, matcher| rule.matcher = matcher,
                        ))
                    }))
                })
        }
    }

    fn setup(
        cx: &mut TestAppContext,
    ) -> (
        Entity<Harness>,
        Entity<RuleEditor<RedirectRule>>,
        &mut VisualTestContext,
    ) {
        let (harness, editor, _, cx) = setup_with(cx);
        (harness, editor, cx)
    }

    fn setup_with(
        cx: &mut TestAppContext,
    ) -> (
        Entity<Harness>,
        Entity<RuleEditor<RedirectRule>>,
        Stores,
        &mut VisualTestContext,
    ) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let stores = stores(
            cx,
            vec![redirect("a", "a.test/*"), redirect("b", "b.test/*")],
        );
        let editor = cx.new(|cx| RuleEditor::new(specs::REDIRECT, &stores, cx));
        save_through(&editor, &stores, Rc::default(), cx);
        let (harness, cx) = cx.add_window_view(|_, cx| {
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
            Harness {
                editor: editor.clone(),
                frame: cx.focus_handle(),
                top_bar: cx.focus_handle(),
                shown: true,
            }
        });
        cx.run_until_parked();
        let stores = Stores::new(&stores.ui, &stores.app, &stores.flows);
        (harness, editor, stores, cx)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect("on screen").center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    fn shown(editor: &Entity<RuleEditor<RedirectRule>>, cx: &mut VisualTestContext) -> String {
        editor.read_with(cx, |editor, _| editor.draft().unwrap().id.clone())
    }

    #[gpui::test]
    fn a_click_on_a_row_shows_its_rule(cx: &mut TestAppContext) {
        let (_, editor, cx) = setup(cx);
        assert_eq!(shown(&editor, cx), "a");
        click(cx, "rule-row-1");
        assert_eq!(shown(&editor, cx), "b");
        // A press with the other button does nothing.
        let at = cx.debug_bounds("rule-row-0").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(shown(&editor, cx), "b");
    }

    #[gpui::test]
    fn the_title_names_the_rule_and_escape_keeps_the_old_name(cx: &mut TestAppContext) {
        let (_, editor, cx) = setup(cx);
        click(cx, "rule-title");
        cx.simulate_input("Search");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            editor.read_with(cx, |editor, cx| editor.draft().unwrap().name == "Untitled"
                && !editor.dirty(cx))
        );
        // One Escape: the screen is still there, with the title back.
        assert!(cx.debug_bounds("rule-title").is_some());

        click(cx, "rule-title");
        cx.simulate_input("Search");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            editor.read_with(cx, |editor, cx| editor.draft().unwrap().name == "Search"
                && editor.dirty(cx))
        );
        // An empty name is no name.
        click(cx, "rule-title");
        cx.simulate_keystrokes("cmd-a backspace enter");
        cx.run_until_parked();
        assert!(editor.read_with(cx, |editor, _| editor.draft().unwrap().name == "Untitled"));
    }

    #[gpui::test]
    fn the_screen_keeps_the_keyboard_as_it_opens_and_after_a_field_goes(cx: &mut TestAppContext) {
        let (harness, editor, cx) = setup(cx);
        // What the frame does on a view change: two frames on, the focus goes back to the
        // frame if what has it is gone. The screen's own focus is on screen.
        harness.update_in(cx, |harness, window, _| {
            crate::views::frame::refocus_when_gone(harness.frame.clone(), window)
        });
        for _ in 0..2 {
            harness.update_in(cx, |_, window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        let in_screen = |cx: &mut VisualTestContext| {
            harness.update_in(cx, |harness, window, cx| {
                !harness.frame.is_focused(window) && harness.frame.contains_focused(window, cx)
            })
        };
        assert!(in_screen(cx));
        cx.simulate_keystrokes("cmd-n");
        assert!(editor.read_with(cx, |editor, _| editor.is_new()));

        // The name field goes with Enter; ⌘N still reaches the screen and asks first.
        click(cx, "rule-title");
        cx.simulate_input("x");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        for _ in 0..2 {
            harness.update_in(cx, |_, window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert!(in_screen(cx));
        cx.simulate_keystrokes("cmd-n");
        assert!(editor.read_with(cx, |editor, _| editor.pending()));
    }

    #[gpui::test]
    fn the_unsaved_bar_asks_and_answers_by_click(cx: &mut TestAppContext) {
        let (_, editor, cx) = setup(cx);
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_path = "/v2".into(), cx)
        });
        click(cx, "rule-row-1");
        assert!(editor.read_with(cx, |editor, _| editor.pending()));
        assert_eq!(shown(&editor, cx), "a");
        // Stay keeps the edits; asked again, Discard drops them and shows the other rule.
        click(cx, "unsaved-stay");
        assert!(editor.read_with(cx, |editor, cx| !editor.pending() && editor.dirty(cx)));
        click(cx, "rule-row-1");
        click(cx, "unsaved-discard");
        assert_eq!(shown(&editor, cx), "b");
        assert!(editor.read_with(cx, |editor, cx| !editor.dirty(cx)));
    }

    fn settle(cx: &mut VisualTestContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
    }

    fn name_of(editor: &Entity<RuleEditor<RedirectRule>>, cx: &mut VisualTestContext) -> String {
        editor.read_with(cx, |editor, _| editor.draft().unwrap().name.clone())
    }

    #[gpui::test]
    fn a_press_on_save_while_naming_saves_the_typed_name(cx: &mut TestAppContext) {
        let (_, editor, stores, cx) = setup_with(cx);
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_path = "/v2".into(), cx)
        });
        cx.run_until_parked();
        click(cx, "rule-title");
        cx.simulate_input("Search");
        click(cx, "rule-save");
        settle(cx);
        assert!(
            cx.debug_bounds("rule-title").is_some(),
            "the field is closed"
        );
        assert!(editor.read_with(cx, |editor, cx| !editor.dirty(cx)));
        assert_eq!(
            stores
                .app
                .read_with(cx, |app, _| app.rules.as_ref().unwrap().redirects[0]
                    .name
                    .clone()),
            "Search"
        );
    }

    #[gpui::test]
    fn a_press_on_another_row_while_naming_keeps_the_name_and_asks(cx: &mut TestAppContext) {
        let (_, editor, cx) = setup(cx);
        click(cx, "rule-title");
        cx.simulate_input("Search");
        click(cx, "rule-row-1");
        assert_eq!(name_of(&editor, cx), "Search");
        assert_eq!(shown(&editor, cx), "a");
        assert!(editor.read_with(cx, |editor, _| editor.pending()));
        assert!(cx.debug_bounds("rule-title").is_some());
    }

    #[gpui::test]
    fn new_rule_while_naming_drops_what_was_typed(cx: &mut TestAppContext) {
        let (_, editor, cx) = setup(cx);
        click(cx, "rule-title");
        cx.simulate_input("Search");
        cx.simulate_keystrokes("cmd-n");
        cx.run_until_parked();
        assert!(editor.read_with(cx, |editor, _| editor.is_new()));
        assert_eq!(name_of(&editor, cx), "Untitled");
        assert!(
            cx.debug_bounds("rule-title").is_some(),
            "the new rule shows its title"
        );
        // Nothing typed reaches the new rule later either.
        for _ in 0..2 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert_eq!(name_of(&editor, cx), "Untitled");
    }

    #[gpui::test]
    fn a_press_into_the_url_keeps_the_name_and_the_focus_goes_there(cx: &mut TestAppContext) {
        let (_, editor, cx) = setup(cx);
        click(cx, "rule-title");
        cx.simulate_input("Search");
        click(cx, "matcher-url");
        for _ in 0..2 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        assert_eq!(name_of(&editor, cx), "Search");
        // Typing goes on in the URL.
        cx.simulate_input("x");
        cx.run_until_parked();
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.draft().unwrap().matcher.url.clone()),
            "a.test/*x"
        );
    }

    #[gpui::test]
    fn the_menu_reaches_the_screen_from_outside_it(cx: &mut TestAppContext) {
        let (harness, editor, stores, cx) = setup_with(cx);
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_path = "/v2".into(), cx)
        });
        harness.update_in(cx, |harness, window, cx| window.focus(&harness.top_bar, cx));
        cx.run_until_parked();
        // Menu ▸ Save: the action goes to the focused element, outside the screen.
        cx.dispatch_action(Save);
        settle(cx);
        assert!(editor.read_with(cx, |editor, cx| !editor.dirty(cx)));
        assert_eq!(
            stores
                .app
                .read_with(cx, |app, _| app.rules.as_ref().unwrap().redirects[0]
                    .to_path
                    .clone()),
            "/v2"
        );
        harness.update_in(cx, |harness, window, cx| window.focus(&harness.top_bar, cx));
        cx.dispatch_action(NewRule);
        cx.run_until_parked();
        assert!(editor.read_with(cx, |editor, _| editor.is_new()));
    }
}
