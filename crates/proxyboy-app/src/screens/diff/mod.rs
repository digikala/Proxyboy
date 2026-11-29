//! Diff: two JSON documents side by side, with what was added, removed and changed.
//! Port of `src/features/diff/DiffScreen.tsx`; the rows are `list` (DiffList.tsx), the
//! inputs `model` (src/store/compare.ts).
//!
//! The text areas are gpui-component code editors (CodeView in the TSX), with the
//! differences painted as text decorations (index.css `.cm-diff-*`).

pub mod list;
pub mod model;

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, App, ClipboardItem, Context, Entity, FontWeight, HighlightStyle, Hsla,
    Role, ScrollHandle, SharedString, StrikethroughStyle, StyledText, Subscription, Task, Window,
};
use gpui_component::input::{
    Editor, EditorState, InputEvent, TextDecoration, TextDecorationCollection,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::select::{SelectEvent, SelectState};

use crate::actions::Back;
use crate::assets;
use crate::bridge::{self, Host};
use crate::model::app::AppModel;
use crate::model::flows::Flows;
use crate::model::ui::{Ui, View};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::status_bar::{hint, status_bar};
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field::field;
use crate::widgets::icon;
use crate::widgets::reveal::reveal_scope;
use crate::widgets::segmented::{segmented, SegmentedOption};
use crate::widgets::select::{select, select_state, Options, SelectOption};
use crate::widgets::tooltip::tooltip;
use list::{DiffList, DiffListEvent, GLYPH_WIDTH, HEADER_HEIGHT, NUMBER_WIDTH, ROW_HEIGHT};
use model::{Compare, CompareSide};
use proxyboy_logic::diff_parts::{
    change_of, count_kinds, display_path, flow_option, flow_source, has_json_body, parse_side,
    side_caption, side_name, status_text, text_marks, ComparePart, Parsed, Side, SideOrigin,
};
use proxyboy_logic::format::{format_bytes, pretty_json};
use proxyboy_logic::json_diff::{diff_json, js_pretty, DiffOptions, DifferenceKind, JsonDiff};

/// Typing pauses this long before both sides are parsed and compared again.
const COMPARE_DELAY: Duration = Duration::from_millis(200);
/// The side pickers list at most this many flows, newest first: a select of thousands is no help.
const MAX_FLOW_OPTIONS: usize = 500;

const SIDES: [Side; 2] = [Side::Left, Side::Right];

fn at(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
    }
}

/// `left` / `right`, as the sentences say it.
fn word(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
    }
}

/// `Left` / `Right`, as the pickers' labels say it.
fn name(side: Side) -> &'static str {
    match side {
        Side::Left => "Left",
        Side::Right => "Right",
    }
}

fn part_noun(part: ComparePart) -> &'static str {
    match part {
        ComparePart::Response => "answer",
        ComparePart::Request => "request",
    }
}

/// Key contexts in which ↑ and ↓ belong to what has the focus.
const OWN_ARROWS: [&str; 8] = [
    "Input",
    "Select",
    "List",
    "PopupMenu",
    "Popover",
    "Dialog",
    "CommandBar",
    "Combobox",
];

pub struct DiffScreen {
    ui: Entity<Ui>,
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    compare: Entity<Compare>,
    editors: [Entity<EditorState>; 2],
    marks: [TextDecorationCollection; 2],
    pickers: [Entity<SelectState<Options>>; 2],
    /// What each picker lists and has chosen, to set them only when that changes.
    picker_shown: [(Options, SharedString); 2],
    /// The flows the pickers offer, for the flows' version and the part they were made for.
    flow_options: Option<(u64, ComparePart, Options)>,
    /// Each side's text as it was when typing paused (`useDebounced`), and the timers.
    settled: [String; 2],
    settling: [Option<(String, Task<()>)>; 2],
    parsed: [Parsed; 2],
    sort_keys: bool,
    diff: Option<Rc<JsonDiff>>,
    /// The difference the bar under the card shows; the first from the start.
    current: usize,
    list: Option<Entity<DiffList>>,
    /// `<main className="overflow-auto">`: a short window scrolls the screen.
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl DiffScreen {
    /// The screen for the frame. It lives while the frame shows it, as the React component
    /// is mounted while its view is; the inputs live on in `Compare`.
    pub fn view(
        ui: &Entity<Ui>,
        app: &Entity<AppModel>,
        flows: &Entity<Flows>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let (ui, app, flows) = (ui.clone(), app.clone(), flows.clone());
        window.use_keyed_state("diff-screen", cx, move |window, cx| {
            DiffScreen::new(ui, app, flows, window, cx)
        })
    }

    fn new(
        ui: Entity<Ui>,
        app: Entity<AppModel>,
        flows: Entity<Flows>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let compare = Compare::global(cx);
        let (left, right) = {
            let c = compare.read(cx);
            (c.left.text.clone(), c.right.text.clone())
        };
        let editor = |text: &str, window: &mut Window, cx: &mut Context<Self>| {
            let text = text.to_string();
            cx.new(|cx| {
                let mut state = EditorState::new(window, cx)
                    .language("json")
                    .line_number(true);
                state.set_value(text, window, cx);
                state
            })
        };
        let editors = [editor(&left, window, cx), editor(&right, window, cx)];
        let marks = [
            editors[0].update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx)),
            editors[1].update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx)),
        ];
        let picker = |window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| select_state(Vec::new(), "", window, cx))
        };
        let pickers = [picker(window, cx), picker(window, cx)];

        let mut subscriptions = vec![
            cx.observe_in(&compare, window, |this, _, window, cx| {
                this.compare_changed(window, cx)
            }),
            cx.observe_in(&flows, window, |this, _, window, cx| {
                this.sync_pickers(window, cx);
                cx.notify();
            }),
            cx.observe(&ui, |_, _, cx| cx.notify()),
            cx.observe(&app, |_, _, cx| cx.notify()),
        ];
        for side in SIDES {
            subscriptions.push(cx.subscribe_in(
                &editors[at(side)],
                window,
                move |this, state, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = state.read(cx).value().to_string();
                        this.compare
                            .update(cx, |compare, cx| compare.set_text(side, text, cx));
                    }
                },
            ));
            subscriptions.push(cx.subscribe_in(
                &pickers[at(side)],
                window,
                move |this, _, event: &SelectEvent<Options>, window, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.pick_source(side, value, window, cx);
                    }
                },
            ));
        }
        // ↓ and ↑ step through the differences while the keyboard is not writing somewhere.
        let this = cx.entity().downgrade();
        subscriptions.push(cx.intercept_keystrokes(move |event, window, cx| {
            let keystroke = &event.keystroke;
            let m = keystroke.modifiers;
            if m.control || m.alt || m.shift || m.platform {
                return;
            }
            let step: isize = match keystroke.key.as_str() {
                "down" => 1,
                "up" => -1,
                _ => return,
            };
            let Some(this) = this.upgrade() else {
                return;
            };
            {
                let ui = this.read(cx).ui.read(cx);
                if ui.view != View::Diff || ui.command_open || ui.dialog.is_some() {
                    return;
                }
            }
            if !this.read(cx).keys_active(cx) {
                return;
            }
            let typing = window
                .context_stack()
                .iter()
                .any(|context| OWN_ARROWS.iter().any(|own| context.contains(own)));
            if typing {
                return;
            }
            this.update(cx, |this, cx| this.go(this.current as isize + step, cx));
            cx.stop_propagation();
        }));

        let mut screen = Self {
            ui,
            app,
            flows,
            compare,
            editors,
            marks,
            pickers,
            picker_shown: Default::default(),
            flow_options: None,
            parsed: [parse_side(&left), parse_side(&right)],
            settled: [left, right],
            settling: [None, None],
            sort_keys: false,
            diff: None,
            current: 0,
            list: None,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        screen.sort_keys = screen.compare.read(cx).sort_keys;
        screen.compute(cx);
        screen.sync_pickers(window, cx);
        screen
    }

    /// Whether ↑ and ↓ are the screen's: differences shown, and no text areas.
    fn keys_active(&self, cx: &App) -> bool {
        self.total() > 0 && !self.compare.read(cx).editing
    }

    fn total(&self) -> usize {
        self.diff.as_ref().map_or(0, |diff| diff.differences.len())
    }

    // ------------------------------------------------------------ following the store

    fn compare_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let compare = self.compare.read(cx);
        let texts = [compare.left.text.clone(), compare.right.text.clone()];
        let sort_keys = compare.sort_keys;
        // The text areas follow loads, swaps, formats and clears; their own edits are
        // already in them.
        for side in SIDES {
            let text = &texts[at(side)];
            let editor = &self.editors[at(side)];
            if editor.read(cx).value().as_ref() != text.as_str() {
                let text = text.clone();
                editor.update(cx, |state, cx| state.set_value(text, window, cx));
            }
            self.settle_later(side, text.clone(), cx);
        }
        if sort_keys != self.sort_keys {
            self.sort_keys = sort_keys;
            self.compute(cx);
        }
        self.sync_marks(cx);
        self.sync_pickers(window, cx);
        cx.notify();
    }

    /// `useDebounced`: the text is taken once it has not changed for `COMPARE_DELAY`.
    fn settle_later(&mut self, side: Side, text: String, cx: &mut Context<Self>) {
        let slot = &mut self.settling[at(side)];
        if text == self.settled[at(side)] {
            *slot = None;
            return;
        }
        if slot.as_ref().is_some_and(|(pending, _)| *pending == text) {
            return;
        }
        let task = cx.spawn({
            let text = text.clone();
            async move |this, cx| {
                cx.background_executor().timer(COMPARE_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    this.settling[at(side)] = None;
                    this.parsed[at(side)] = parse_side(&text);
                    this.settled[at(side)] = text;
                    this.compute(cx);
                    this.sync_marks(cx);
                    cx.notify();
                });
            }
        });
        *slot = Some((text, task));
    }

    /// Both sides parsed and compared, from the settled texts.
    fn compute(&mut self, cx: &mut Context<Self>) {
        let diff = match (&self.parsed[0], &self.parsed[1]) {
            (Parsed::Ok(left), Parsed::Ok(right)) => Some(Rc::new(diff_json(
                left,
                right,
                DiffOptions {
                    sort_keys: self.sort_keys,
                },
            ))),
            _ => None,
        };
        self.diff = diff;
        // A new comparison starts at its first difference.
        self.current = 0;
        self.sync_list(cx);
    }

    /// The list follows the comparison, the fold option and the current difference.
    fn sync_list(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.diff.clone() else {
            self.list = None;
            return;
        };
        let show_unchanged = self.compare.read(cx).show_unchanged;
        let current = (self.current < diff.differences.len()).then_some(self.current);
        match &self.list {
            Some(list) => list.update(cx, |list, cx| list.set(&diff, show_unchanged, current, cx)),
            None => {
                let list = cx.new(|_| DiffList::new(diff, show_unchanged, current));
                self._subscriptions.push(cx.subscribe(
                    &list,
                    |this, _, event: &DiffListEvent, cx| {
                        let DiffListEvent::Pick(difference) = event;
                        this.current = *difference;
                        this.sync_list(cx);
                        cx.notify();
                    },
                ));
                self.list = Some(list);
            }
        }
    }

    /// The differences inside each side's text area, while the text areas are shown and
    /// hold the texts the comparison was made of. Older marks follow the edits meanwhile.
    fn sync_marks(&mut self, cx: &mut Context<Self>) {
        let editing = self.compare.read(cx).editing;
        let t = cx.tokens().clone();
        for side in SIDES {
            let marks = &self.marks[at(side)];
            let Some(diff) = self.diff.as_ref().filter(|_| editing) else {
                marks.clear(cx);
                continue;
            };
            let text = &self.settled[at(side)];
            if self.editors[at(side)].read(cx).value().as_ref() != text.as_str() {
                continue;
            }
            let decorations = text_marks(diff, side, text)
                .into_iter()
                .filter(|m| m.from < m.to && m.to <= text.len())
                .map(|m| TextDecoration::new(m.from..m.to, mark_style(m.kind, &t)))
                .collect();
            marks.set(decorations, cx);
        }
    }

    /// The pickers list the flows with a JSON body of the part, the side's own source, and
    /// "Pasted text".
    fn sync_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (version, part) = (self.flows.read(cx).version, self.compare.read(cx).part);
        let fresh = matches!(&self.flow_options, Some((v, p, _)) if *v == version && *p == part);
        if !fresh {
            let flows = self.flows.read(cx);
            let options = flows
                .order
                .iter()
                .rev()
                .filter_map(|id| flows.by_id.get(id))
                .filter(|flow| has_json_body(flow, part))
                .take(MAX_FLOW_OPTIONS)
                .map(|flow| SelectOption::new(format!("flow:{}", flow.id), flow_option(flow)))
                .collect();
            self.flow_options = Some((version, part, options));
        }
        let listed = self
            .flow_options
            .as_ref()
            .map(|(_, _, options)| options.clone())
            .unwrap_or_default();
        for side in SIDES {
            let state = self.compare.read(cx).side(side).clone();
            let value: SharedString = match &state.origin {
                SideOrigin::Flow { id, .. } => format!("flow:{id}").into(),
                SideOrigin::File { .. } => "file".into(),
                SideOrigin::Pasted => "pasted".into(),
            };
            let mut options = vec![SelectOption::new(
                "pasted",
                if state.origin == SideOrigin::Pasted && state.text.trim().is_empty() {
                    "Pick a flow, paste JSON or open a file"
                } else {
                    "Pasted text"
                },
            )];
            if let SideOrigin::File { path } = &state.origin {
                options.push(SelectOption::new("file", format!("File · {path}")));
            }
            // The side's own flow stays listed when it has left the list (dropped, or no
            // JSON body of this kind).
            if let SideOrigin::Flow { id, .. } = &state.origin {
                if !listed.iter().any(|option| option.value == value) {
                    let label = match self.flows.read(cx).by_id.get(id) {
                        Some(flow) => flow_option(flow),
                        None => format!("#{id} · no longer captured"),
                    };
                    options.push(SelectOption::new(value.clone(), label));
                }
            }
            options.extend(listed.iter().cloned());
            let shown = &mut self.picker_shown[at(side)];
            if shown.0 != options {
                shown.0 = options.clone();
                shown.1 = value.clone();
                self.pickers[at(side)].update(cx, |picker, cx| {
                    picker.set_items(options, window, cx);
                    picker.set_selected_value(&value, window, cx);
                });
            } else if shown.1 != value {
                shown.1 = value.clone();
                self.pickers[at(side)].update(cx, |picker, cx| {
                    picker.set_selected_value(&value, window, cx)
                });
            }
        }
    }

    // ------------------------------------------------------------ what can be done

    fn toast(&self, message: impl Into<SharedString>, cx: &mut App) {
        self.ui.update(cx, |ui, cx| ui.show_toast(message, cx));
    }

    /// Fills a side with one body of a captured flow. False when there was nothing to
    /// fill it with.
    fn load_flow(&self, side: Side, id: u64, part: ComparePart, cx: &mut App) -> bool {
        let Some(detail) = bridge::host(cx).get_flow(id) else {
            self.toast(format!("Flow #{id} is no longer captured"), cx);
            return false;
        };
        let body = match part {
            ComparePart::Request => detail.request_body.as_ref(),
            ComparePart::Response => detail.response_body.as_ref(),
        };
        let text = body.and_then(|body| body.text.as_deref()).unwrap_or("");
        if text.trim().is_empty() {
            self.toast(format!("Flow #{id} has no {} body", part_noun(part)), cx);
            return false;
        }
        let side_value = CompareSide {
            text: pretty_json(text),
            source: flow_source(part, id, &detail.summary.method, &detail.summary.url),
        };
        self.compare
            .update(cx, |compare, cx| compare.load(side, side_value, cx));
        true
    }

    fn pick_source(
        &mut self,
        side: Side,
        value: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if value == "pasted" {
            self.compare
                .update(cx, |compare, cx| compare.detach(side, cx));
        } else if let Some(id) = value.strip_prefix("flow:").and_then(|id| id.parse().ok()) {
            let part = self.compare.read(cx).part;
            self.load_flow(side, id, part, cx);
        }
        // The select is the side's: what did not load goes back to what the side holds.
        self.picker_shown[at(side)].1 = SharedString::default();
        self.sync_pickers(window, cx);
        cx.notify();
    }

    /// Answers or requests: sides that came from flows are filled again with the other body.
    fn switch_part(&mut self, part: ComparePart, cx: &mut Context<Self>) {
        self.compare
            .update(cx, |compare, cx| compare.set_part(part, cx));
        for side in SIDES {
            let origin = self.compare.read(cx).side(side).origin.clone();
            if let SideOrigin::Flow { id, part: had } = origin {
                if had != part {
                    self.load_flow(side, id, part, cx);
                }
            }
        }
    }

    fn open_file(&mut self, side: Side, cx: &mut Context<Self>) {
        let picked = Host::pick_file(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Some(path)) = picked.await else {
                return;
            };
            let read = cx.update(|cx| bridge::host(cx).read_text_file(path.clone()));
            let result = read.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(text) => {
                    let value = CompareSide {
                        text: pretty_json(&text),
                        source: path,
                    };
                    this.compare
                        .update(cx, |compare, cx| compare.load(side, value, cx));
                }
                Err(error) => this.toast(error, cx),
            });
        })
        .detach();
    }

    fn format_side(&mut self, side: Side, cx: &mut Context<Self>) {
        let text = self.compare.read(cx).side(side).text.clone();
        match parse_side(&text) {
            Parsed::Ok(value) => {
                let pretty = js_pretty(&value);
                self.compare
                    .update(cx, |compare, cx| compare.set_text(side, pretty, cx));
            }
            _ => self.toast(format!("The {} side is not valid JSON", word(side)), cx),
        }
    }

    fn clear_side(&mut self, side: Side, cx: &mut Context<Self>) {
        self.compare.update(cx, |compare, cx| {
            compare.load(side, CompareSide::default(), cx)
        });
    }

    fn copy(&self, text: String, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.toast(format!("Copied {text}"), cx);
    }

    /// Steps to a difference, round the ends, and brings it into view.
    fn go(&mut self, index: isize, cx: &mut Context<Self>) {
        let total = self.total();
        if total == 0 {
            return;
        }
        let next = index.rem_euclid(total as isize) as usize;
        self.current = next;
        self.sync_list(cx);
        if let Some(list) = &self.list {
            list.read(cx).scroll_to(next);
        }
        cx.notify();
    }

    fn toggle_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (editing, left_empty, right_empty) = {
            let c = self.compare.read(cx);
            (
                c.editing,
                c.left.text.trim().is_empty(),
                c.right.text.trim().is_empty(),
            )
        };
        let next = !editing;
        self.compare
            .update(cx, |compare, cx| compare.set_editing(next, cx));
        if !next {
            return;
        }
        // Straight into the side that still needs text, else the left one.
        let target = if left_empty || !right_empty { 0 } else { 1 };
        let editor = self.editors[target].clone();
        cx.defer_in(window, move |_, window, cx| {
            editor.update(cx, |state, cx| state.focus(window, cx));
        });
    }

    // ------------------------------------------------------------ drawing

    fn title(&self, empty: bool, t: &Tokens, cx: &App) -> impl IntoElement {
        let compare = self.compare.read(cx);
        let heading = div()
            .min_w_0()
            .flex_grow_1()
            .flex_basis(px(320.))
            .truncate()
            .font_family(assets::MONO)
            .text_size(px(17.))
            .font_weight(FontWeight::MEDIUM);
        let heading = if empty {
            heading.child("Diff")
        } else {
            let left = side_name(&compare.left.origin, &compare.left.text);
            let right = side_name(&compare.right.origin, &compare.right.text);
            let against = left.len() + 1..left.len() + 1 + "against".len();
            heading.child(
                StyledText::new(format!("{left} against {right}")).with_highlights([(
                    against,
                    HighlightStyle {
                        color: Some(t.faint),
                        ..Default::default()
                    },
                )]),
            )
        };
        let counts = self.diff.as_ref().map(|diff| count_kinds(diff));
        let chip = |glyph: &'static str, text: String, color: Hsla| {
            div()
                .flex()
                .gap(px(5.))
                .rounded(px(3.))
                .border_1()
                .border_color(t.strong)
                .px(px(8.))
                .py(px(2.))
                .text_color(color)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(glyph))
                .child(text)
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .child(heading)
            .when_some(counts, |this, counts| {
                this.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .font_family(assets::MONO)
                        .text_size(px(12.))
                        .child(chip("+", format!("{} added", counts.added), t.fg))
                        .child(chip("−", format!("{} removed", counts.removed), t.err))
                        .child(chip("~", format!("{} changed", counts.changed), t.wire)),
                )
            })
    }

    fn controls(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compare = self.compare.read(cx);
        let (part, editing, sort_keys, show_unchanged) = (
            compare.part,
            compare.editing,
            compare.sort_keys,
            compare.show_unchanged,
        );
        let _ = window;
        let picker = |side: Side, cx: &mut Context<Self>| {
            field(("diff-side-label", at(side)), name(side))
                .min_w_0()
                .flex_grow_1()
                .flex_shrink_1()
                .flex_basis(px(280.))
                .child(select(&self.pickers[at(side)], false, false, cx).w_full())
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_end()
            .gap(px(12.))
            .child(picker(Side::Left, cx))
            .child(picker(Side::Right, cx))
            .child(
                segmented(
                    "diff-part",
                    vec![
                        SegmentedOption::new(ComparePart::Response, "Answers"),
                        SegmentedOption::new(ComparePart::Request, "Requests"),
                    ],
                    part,
                    "Compare",
                )
                .on_change(cx.listener(|this, part: &ComparePart, _, cx| {
                    this.switch_part(*part, cx)
                })),
            )
            .child(
                button("diff-editing")
                    .pressed(editing)
                    .h(px(30.))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_editing(window, cx)))
                    .child(if editing {
                        "Show differences"
                    } else {
                        "Paste JSON…"
                    }),
            )
            .child(
                div()
                    .flex()
                    .h(px(30.))
                    .items_center()
                    .gap(px(16.))
                    .child(
                        checkbox("diff-sort-keys", sort_keys)
                            .label("Sort keys")
                            .title("Lay out object members alphabetically. Member order never counts as a difference.")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                let checked = *checked;
                                this.compare
                                    .update(cx, |compare, cx| compare.set_sort_keys(checked, cx));
                            })),
                    )
                    .child(
                        checkbox("diff-show-unchanged", show_unchanged)
                            .label("Show unchanged lines")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                let checked = *checked;
                                this.compare.update(cx, |compare, cx| {
                                    compare.set_show_unchanged(checked, cx)
                                });
                                this.sync_list(cx);
                            })),
                    ),
            )
    }

    /// The caption over one side, with what can be done to it.
    fn side_header(&self, side: Side, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.compare.read(cx).side(side).clone();
        let edited = state.text != state.original;
        // For a flow, the source carries its method and address after the id.
        let address = match state.origin {
            SideOrigin::Flow { .. } => state
                .source
                .split(" · ")
                .skip(1)
                .collect::<Vec<_>>()
                .join(" · "),
            _ => String::new(),
        };
        let has_text = !state.text.trim().is_empty();
        let id = |name: &'static str| (name, at(side));
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .child(caption(side_caption(&state.origin, edited)).flex_none())
            .child(
                div()
                    .id(id("diff-source"))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_family(assets::MONO)
                    .text_size(px(10.))
                    .text_color(t.faint)
                    .when(!state.source.is_empty(), |this| {
                        this.tooltip(tooltip(state.source.clone()))
                    })
                    .when(!address.is_empty(), |this| {
                        this.child(format!("· {address}"))
                    }),
            )
            .child(
                button(id("diff-open"))
                    .aria_label(format!("Open a file on the {} side", word(side)))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_file(side, cx)))
                    .child("Open file"),
            )
            .child(
                button(id("diff-format"))
                    .aria_label(format!("Format the {} side", word(side)))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .disabled(!has_text)
                    .on_click(cx.listener(move |this, _, _, cx| this.format_side(side, cx)))
                    .child("Format"),
            )
            .child(
                button(id("diff-clear"))
                    .aria_label(format!("Clear the {} side", word(side)))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .disabled(state.text.is_empty())
                    .on_click(cx.listener(move |this, _, _, cx| this.clear_side(side, cx)))
                    .child("Clear"),
            )
    }

    fn card_header(&self, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .h(HEADER_HEIGHT)
            .items_center()
            .border_b_1()
            .border_color(t.line)
            .bg(t.panel)
            .child(div().w(NUMBER_WIDTH).flex_none())
            .child(self.side_header(Side::Left, t, cx))
            .child(
                div()
                    .w(GLYPH_WIDTH)
                    .flex_none()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("diff-swap")
                            .group("diff-swap")
                            .role(Role::Button)
                            .aria_label("Swap sides")
                            .flex()
                            .size(px(22.))
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(t.strong)
                            .text_color(t.muted)
                            .hover(|s| s.bg(t.hover).text_color(t.fg))
                            .tooltip(tooltip("Swap sides"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.compare.update(cx, |compare, cx| compare.swap(cx))
                            }))
                            .child(
                                icon("arrow-left-right", px(12.), t.muted)
                                    .group_hover("diff-swap", |s| s.text_color(t.fg)),
                            ),
                    ),
            )
            .child(self.side_header(Side::Right, t, cx))
    }

    fn editors_view(&self, t: &Tokens, cx: &App) -> impl IntoElement {
        let compare = self.compare.read(cx);
        let side_view = |side: Side| {
            let text = &compare.side(side).text;
            div()
                .id(("diff-side", at(side)))
                .role(Role::Group)
                .aria_label(format!("{} side", name(side)))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .bg(t.field)
                .child(
                    div()
                        // ⌘F inside is the editor's own find box (its search panel,
                        // until the shared CodeView of WP10), and Edit ▸ Find… is
                        // played back to it by the frame.
                        .key_context("CodeView")
                        .flex_1()
                        .min_h_0()
                        // A code editor uses Escape itself, to close what it has open.
                        .on_action(|_: &Back, _, _| {})
                        .child(
                            Editor::new(&self.editors[at(side)])
                                .appearance(false)
                                .bordered(false)
                                .size_full()
                                .font_family(assets::MONO)
                                .text_size(px(12.))
                                .line_height(px(21.))
                                .bg(t.field),
                        ),
                )
                .child(editor_status(side, text, &self.parsed[at(side)], t))
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(div().w(NUMBER_WIDTH).flex_none())
            .child(side_view(Side::Left))
            .child(div().w(GLYPH_WIDTH).flex_none())
            .child(side_view(Side::Right))
    }

    fn current_bar(&self, diff: &JsonDiff, t: &Tokens, cx: &mut Context<Self>) -> impl IntoElement {
        let total = diff.differences.len();
        let bar = div()
            .id("diff-current")
            .role(Role::Status)
            .flex_none()
            .rounded(px(8.))
            .border_1()
            .px(px(14.))
            .py(px(10.))
            .font_family(assets::MONO)
            .text_size(px(12.));
        let Some(difference) = diff.differences.get(self.current).filter(|_| total > 0) else {
            return bar
                .border_color(t.line)
                .bg(t.panel)
                .text_color(t.muted)
                .child("The two documents are the same.")
                .into_any_element();
        };
        let (from, to) = change_of(diff, difference);
        let (from, to) = (from.unwrap_or_default(), to.unwrap_or_default());
        let change = div().flex().min_w_0().gap(px(7.)).overflow_hidden();
        let change = match difference.kind {
            DifferenceKind::Added => change
                .child(div().text_color(t.faint).child("added"))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.wire)
                        .child(to),
                ),
            DifferenceKind::Removed => change
                .child(div().text_color(t.faint).child("removed"))
                .child(div().truncate().text_color(t.err).child(
                    StyledText::new(from.clone()).with_highlights([(
                        0..from.len(),
                        HighlightStyle {
                            strikethrough: Some(StrikethroughStyle {
                                thickness: px(1.),
                                color: Some(t.err),
                            }),
                            ..Default::default()
                        },
                    )]),
                )),
            DifferenceKind::Changed => change
                .child(div().truncate().text_color(t.muted).child(from))
                .child(div().flex_none().text_color(t.faint).child("→"))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.wire)
                        .child(to),
                ),
        };
        let path = difference.path.clone();
        bar.flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .border_color(t.wire)
            .bg(t.wire_bg)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .min_w_0()
                    .flex_grow_1()
                    .flex_basis(px(240.))
                    .items_center()
                    .gap_x(px(12.))
                    .gap_y(px(4.))
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.muted)
                            .child(format!("{} of {total}", self.current + 1)),
                    )
                    .child(
                        div()
                            .id("diff-path")
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .tooltip(tooltip(path.clone()))
                            .child(display_path(&path)),
                    )
                    .child(change),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .ml_auto()
                    .gap(px(6.))
                    .child(
                        button("diff-previous")
                            .aria_label("Previous difference")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .px(px(8.))
                            .title("Previous difference (↑)")
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.go(this.current as isize - 1, cx)
                                }),
                            )
                            .child("↑"),
                    )
                    .child(
                        button("diff-next")
                            .aria_label("Next difference")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .px(px(8.))
                            .title("Next difference (↓)")
                            .on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.go(this.current as isize + 1, cx)
                                }),
                            )
                            .child("↓"),
                    )
                    .child(
                        button("diff-copy-path")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .title(format!("Copy {path}"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.copy(path.clone(), cx)),
                            )
                            .child("Copy path"),
                    ),
            )
            .into_any_element()
    }
}

/// index.css `.cm-diff-added`, `.cm-diff-removed`, `.cm-diff-changed`.
fn mark_style(kind: DifferenceKind, t: &Tokens) -> HighlightStyle {
    match kind {
        DifferenceKind::Added => HighlightStyle {
            background_color: Some(Hsla {
                a: t.fg.a * 0.16,
                ..t.fg
            }),
            ..Default::default()
        },
        DifferenceKind::Removed => HighlightStyle {
            background_color: Some(t.err_bg),
            strikethrough: Some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(t.err),
            }),
            ..Default::default()
        },
        DifferenceKind::Changed => HighlightStyle {
            background_color: Some(Hsla {
                a: t.wire.a * 0.28,
                ..t.wire
            }),
            ..Default::default()
        },
    }
}

/// The parser's verdict under a side's text area.
fn editor_status(side: Side, text: &str, parsed: &Parsed, t: &Tokens) -> impl IntoElement {
    div()
        .id(("diff-editor-status", at(side)))
        .role(Role::Status)
        .flex()
        .flex_none()
        .h(px(24.))
        .items_center()
        .gap(px(6.))
        .border_t_1()
        .border_color(t.line)
        .px(px(10.))
        .font_family(assets::MONO)
        .text_size(px(11.))
        .map(|this| match parsed {
            Parsed::Empty => this.child(
                div()
                    .text_color(t.faint)
                    .child("Paste or type JSON, or open a file"),
            ),
            Parsed::Error(message) => this.tooltip(tooltip(message.clone())).child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(t.err)
                    .child(message.clone()),
            ),
            Parsed::Ok(_) => this.child(div().text_color(t.muted).child(format!(
                "Valid JSON · {}",
                format_bytes(Some(text.len() as u64))
            ))),
        })
}

/// Why there is nothing to show yet: one sentence per side that is empty or broken.
fn problems(parsed: &[Parsed; 2], t: &Tokens) -> impl IntoElement {
    let body = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .px(px(16.))
        .py(px(24.))
        .text_center()
        .items_center();
    if matches!(parsed, [Parsed::Empty, Parsed::Empty]) {
        return body.child(
            div()
                .text_color(t.faint)
                .child("Pick a captured flow for each side, paste JSON or open a file."),
        );
    }
    body.children(
        SIDES
            .into_iter()
            .filter_map(|side| match &parsed[at(side)] {
                Parsed::Empty => Some(div().text_color(t.faint).child(format!(
                    "The {} side is empty: pick a flow, paste JSON or open a file.",
                    word(side)
                ))),
                Parsed::Error(message) => Some(div().text_color(t.err).child(format!(
                    "The {} side is not valid JSON: {message}",
                    word(side)
                ))),
                Parsed::Ok(_) => None,
            }),
    )
}

impl Render for DiffScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (editing, empty) = {
            let c = self.compare.read(cx);
            (
                c.editing,
                c.left.text.trim().is_empty() && c.right.text.trim().is_empty(),
            )
        };
        let problem = SIDES
            .into_iter()
            .find_map(|side| match &self.parsed[at(side)] {
                Parsed::Error(_) => Some(format!("the {} side is not valid JSON", word(side))),
                Parsed::Empty if !empty => Some(format!("the {} side is empty", word(side))),
                _ => None,
            });
        let status = status_text(
            self.diff.as_deref(),
            self.compare.read(cx).sort_keys,
            problem.as_deref(),
        );

        let header = self.card_header(&t, cx).into_any_element();
        let card = div()
            .flex()
            .flex_col()
            .min_h(px(160.))
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .child(header);
        let card = if editing {
            card.flex_1().child(self.editors_view(&t, cx))
        } else if let Some(list) = &self.list {
            // As tall as its rows, and no taller than the room left.
            let rows = list.read(cx).len() as f32;
            let height = HEADER_HEIGHT + ROW_HEIGHT * rows + px(2.);
            card.h(height)
                .flex_shrink_1()
                .child(div().flex_1().min_h_0().child(list.clone()))
        } else {
            card.flex_none().child(problems(&self.parsed, &t))
        };
        let bar = match (&self.diff, editing) {
            (Some(diff), false) => Some(self.current_bar(&diff.clone(), &t, cx)),
            _ => None,
        };

        let ui = self.ui.clone();
        let this = cx.entity().downgrade();
        let step = move |by: isize| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| this.go(this.current as isize + by, cx));
            }
        };
        let hints = vec![
            hint("⌘K", "command", {
                let ui = ui.clone();
                move |_, cx| ui.update(cx, |ui, cx| ui.set_command_open(true, cx))
            }),
            hint("↓", "next difference", step(1)),
            hint("↑", "previous", step(-1)),
            hint("esc", "capture", move |_, cx| {
                ui.update(cx, |ui, cx| ui.set_view(View::Capture, cx))
            }),
        ];

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(reveal_scope(
                        "diff-main-reveal",
                        &self.scroll,
                        div()
                            .id("diff-main")
                            .debug_selector(|| "diff-main".into())
                            .flex()
                            .flex_col()
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .gap(px(20.))
                            .px(px(24.))
                            .py(px(20.))
                            .child(self.title(empty, &t, cx))
                            .child(self.controls(window, cx))
                            .child(card)
                            .children(bar),
                    ))
                    .vertical_scrollbar(&self.scroll),
            )
            .child(status_bar(&self.ui, &self.app).hints(hints).child(status))
    }
}
