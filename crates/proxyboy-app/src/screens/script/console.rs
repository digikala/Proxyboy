//! `ScriptConsole` of `src/features/scripting/ScriptConsole.tsx`: what one script logged,
//! newest at the bottom, refreshed while it is shown.
//!
//! The engine keeps one console for all scripts; this view asks it every 700 ms for the
//! lines after the last it saw and keeps those of its own rule, at most 500. The lines
//! wrap, so they are a measured `list` (ARCHITECTURE.md §7). New lines bring the view to
//! the end while it is within 24px of it, as the TSX's `pinnedToBottom` does.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, list, prelude::*, px, App, Context, FontWeight, Hsla, ListAlignment, ListSizingBehavior,
    ListState, Role, SharedString, Task, Window,
};
use gpui_base::{SelectableText, TextSelectionHandle};
use proxyboy_core::script::ScriptLogEntry;

use super::parts::{origin, origin_title};
use crate::assets;
use crate::bridge;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::button::{button, ButtonSize, ButtonVariant};
use crate::widgets::caption::caption;
use crate::widgets::card::card;
use crate::widgets::tooltip::tooltip;
use proxyboy_logic::format::format_clock_local;

/// How often the console asks the engine for new lines while the screen is open.
const CONSOLE_POLL_MS: u64 = 700;
const MAX_CONSOLE_LINES: usize = 500;
/// How near the end the view may be and still follow new lines (`< 24` in the TSX).
const PINNED_WITHIN: f32 = 24.;
/// `py-1.5` of the list.
const LIST_PADDING_Y: f32 = 6.;

/// The engine's lines after a sequence number, and emptying its console.
type Fetch = Rc<dyn Fn(u64, &App) -> Vec<ScriptLogEntry>>;
type Clear = Rc<dyn Fn(&App)>;

/// In tests, the engine's console the screen's consoles read in place of the bridge.
#[cfg(test)]
pub(crate) struct TestLogs(pub Fetch, pub Clear);

#[cfg(test)]
impl gpui::Global for TestLogs {}

/// `LEVEL_CLASS`
fn level_color(level: &str, t: &Tokens) -> Hsla {
    match level {
        "warn" => t.warn,
        "error" => t.err,
        _ => t.muted,
    }
}

/// `MESSAGE_CLASS`: the message of a warning or an error takes its level's colour; the
/// rest is plain text.
fn message_color(level: &str, t: &Tokens) -> Hsla {
    match level {
        "warn" => t.warn,
        "error" => t.err,
        _ => t.fg,
    }
}

pub struct ScriptConsole {
    rule_id: String,
    entries: Vec<ScriptLogEntry>,
    last_seq: u64,
    list: ListState,
    /// The lines are one selectable document, as the `selectable` log is.
    selection: TextSelectionHandle,
    fetch: Fetch,
    clear: Clear,
    _poll: Task<()>,
}

impl ScriptConsole {
    /// The console of `rule_id`, reading the engine through the bridge.
    pub fn new(rule_id: String, cx: &mut Context<Self>) -> Self {
        #[cfg(test)]
        if let Some(TestLogs(fetch, clear)) = cx.try_global::<TestLogs>() {
            let (fetch, clear) = (fetch.clone(), clear.clone());
            return Self::with_source(rule_id, fetch, clear, cx);
        }
        Self::with_source(
            rule_id,
            Rc::new(|after, cx| bridge::host(cx).get_script_logs(after)),
            Rc::new(|cx| bridge::host(cx).clear_script_logs()),
            cx,
        )
    }

    fn with_source(rule_id: String, fetch: Fetch, clear: Clear, cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(240.));
        // Polls at once, then every 700 ms, for as long as the console is shown.
        let _poll = cx.spawn(async move |this, cx| loop {
            if this.update(cx, |this, cx| this.poll(cx)).is_err() {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(CONSOLE_POLL_MS))
                .await;
        });
        Self {
            rule_id,
            entries: Vec::new(),
            last_seq: 0,
            list,
            selection: TextSelectionHandle::new("", cx),
            fetch,
            clear,
            _poll,
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let fresh = (self.fetch)(self.last_seq, cx);
        self.take(fresh, cx);
    }

    /// The lines after `last_seq`: those of this rule join the end, the oldest go past
    /// `MAX_CONSOLE_LINES`.
    fn take(&mut self, fresh: Vec<ScriptLogEntry>, cx: &mut Context<Self>) {
        let Some(last) = fresh.last() else {
            return;
        };
        self.last_seq = last.seq;
        let before = self.entries.len();
        self.entries.extend(
            fresh
                .into_iter()
                .filter(|entry| entry.rule_id == self.rule_id),
        );
        let added = self.entries.len() - before;
        if added == 0 {
            return;
        }
        let pinned = self.pinned_to_bottom();
        self.list.splice(before..before, added);
        let over = self.entries.len().saturating_sub(MAX_CONSOLE_LINES);
        if over > 0 {
            self.entries.drain(..over);
            self.list.splice(0..over, 0);
        }
        if pinned {
            self.list.scroll_to_end();
        }
        cx.notify();
    }

    /// Follow new output unless the user has scrolled up to read something: the view is
    /// within 24px of the end of the lines it holds now. A list not laid out yet (none
    /// shown, or just cleared) is at its end.
    fn pinned_to_bottom(&self) -> bool {
        let viewport = self.list.viewport_bounds().size.height;
        if viewport <= px(0.) {
            return true;
        }
        let top = -self.list.scroll_px_offset_for_scrollbar().y;
        // The list's own `py-1.5` below the last line, which its maximum leaves out.
        let end = self.list.max_offset_for_scrollbar().y + px(LIST_PADDING_Y);
        end - top < px(PINNED_WITHIN)
    }

    /// The engine keeps one console for all scripts, so this empties it for every script.
    fn clear(&mut self, cx: &mut Context<Self>) {
        (self.clear)(cx);
        self.entries.clear();
        self.list.reset(0);
        cx.notify();
    }

    fn row(&self, index: usize, t: &Tokens) -> gpui::AnyElement {
        let Some(entry) = self.entries.get(index) else {
            return div().into_any_element();
        };
        let order = entry.seq * 4;
        let text = |column: u64, id: &str, text: String| {
            SelectableText::with_handle(
                SharedString::from(format!("console-{id}-{}", entry.seq)),
                self.selection.clone(),
                text,
            )
            .document_order(order + column)
            .selection_color(t.wire_bg)
        };
        // `grid min-h-6 grid-cols-[96px_44px_minmax(0,1fr)_auto] items-start gap-x-3
        // px-3.5 py-[3px]`
        div()
            .debug_selector(|| format!("console-row-{index}"))
            .flex()
            .items_start()
            .gap(px(12.))
            .min_h(px(24.))
            .px(px(14.))
            .py(px(3.))
            .w_full()
            .child(div().flex_none().w(px(96.)).text_color(t.faint).child(text(
                0,
                "time",
                format_clock_local(entry.time),
            )))
            .child(
                div()
                    .flex_none()
                    .w(px(44.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(level_color(&entry.level, t))
                    .child(text(1, "level", entry.level.clone())),
            )
            .child(
                // `whitespace-pre-wrap [overflow-wrap:anywhere]`
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(message_color(&entry.level, t))
                    .child(text(2, "message", entry.message.clone())),
            )
            .child(
                // `max-w-[260px] truncate text-faint`, the phase's function and the URL
                // as its title
                div()
                    .id(("console-origin", entry.seq))
                    .flex_none()
                    .max_w(px(260.))
                    .truncate()
                    .text_color(t.faint)
                    .tooltip(tooltip(origin_title(entry)))
                    .child(text(3, "origin", origin(entry))),
            )
            .into_any_element()
    }
}

impl Render for ScriptConsole {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let empty = self.entries.is_empty();
        let this = cx.entity().downgrade();
        // `Card className="overflow-hidden"`
        card(&t)
            .overflow_hidden()
            .child(
                // `flex items-center gap-3 border-b border-line px-3 py-2`
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .border_b_1()
                    .border_color(t.line)
                    .px(px(12.))
                    .py(px(8.))
                    .child(caption("Console"))
                    .child(
                        div().ml_auto().debug_selector(|| "console-clear".into()).child(
                        button("console-clear")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Xs)
                            .disabled(empty)
                            .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                            .child("Clear"),
                        ),
                    ),
            )
            .map(|this_card| {
                if empty {
                    // `px-3.5 py-3 text-[12px] text-faint`
                    this_card.child(
                        div()
                            .px(px(14.))
                            .py(px(12.))
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child("Nothing logged yet: what the script passes to console.log(), and the errors it throws, show here."),
                    )
                } else {
                    // `role="log"`, `selectable max-h-[240px] overflow-auto py-1.5
                    // font-mono text-[12px]`
                    this_card.child(
                        div()
                            .id("script-console")
                            .role(Role::Log)
                            .aria_label("Console of this script")
                            .flex()
                            .flex_col()
                            .max_h(px(240.))
                            .font_family(assets::MONO)
                            .text_size(px(12.))
                            .child(
                                list(self.list.clone(), move |index, _, cx| {
                                    let t = cx.tokens().clone();
                                    this.upgrade()
                                        .map(|console| console.read(cx).row(index, &t))
                                        .unwrap_or_else(|| div().into_any_element())
                                })
                                .with_sizing_behavior(ListSizingBehavior::Infer)
                                .w_full()
                                .max_h(px(240.))
                                .py(px(LIST_PADDING_Y)),
                            ),
                    )
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use proxyboy_core::script::Phase;
    use std::cell::RefCell;

    fn entry(seq: u64, rule_id: &str) -> ScriptLogEntry {
        ScriptLogEntry {
            seq,
            time: 0,
            level: "log".into(),
            rule_id: rule_id.into(),
            rule_name: String::new(),
            phase: Phase::Request,
            url: "https://api.test/a".into(),
            message: format!("line {seq}"),
        }
    }

    /// An engine console of `lines`, and the `after` of every poll.
    fn console(
        lines: Rc<RefCell<Vec<ScriptLogEntry>>>,
        asked: Rc<RefCell<Vec<u64>>>,
        cx: &mut TestAppContext,
    ) -> gpui::Entity<ScriptConsole> {
        let cleared = lines.clone();
        cx.new(|cx| {
            ScriptConsole::with_source(
                "mine".into(),
                Rc::new(move |after, _| {
                    asked.borrow_mut().push(after);
                    lines
                        .borrow()
                        .iter()
                        .filter(|entry| entry.seq > after)
                        .cloned()
                        .collect()
                }),
                Rc::new(move |_| cleared.borrow_mut().clear()),
                cx,
            )
        })
    }

    #[gpui::test]
    fn polls_at_once_and_keeps_only_its_rules_lines(cx: &mut TestAppContext) {
        let lines = Rc::new(RefCell::new(vec![
            entry(1, "mine"),
            entry(2, "other"),
            entry(3, "mine"),
        ]));
        let asked = Rc::new(RefCell::new(Vec::new()));
        let console = console(lines.clone(), asked.clone(), cx);
        cx.run_until_parked();
        console.read_with(cx, |console, _| {
            assert_eq!(
                console.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
                [1, 3]
            );
            assert_eq!(console.last_seq, 3);
            assert_eq!(console.list.item_count(), 2);
        });
        lines.borrow_mut().push(entry(4, "other"));
        lines.borrow_mut().push(entry(5, "mine"));
        cx.executor()
            .advance_clock(Duration::from_millis(CONSOLE_POLL_MS));
        cx.run_until_parked();
        assert_eq!(*asked.borrow(), [0, 3]);
        console.read_with(cx, |console, _| {
            assert_eq!(
                console.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
                [1, 3, 5]
            );
            assert_eq!(console.list.item_count(), 3);
        });
        // Only other scripts logged: nothing to show, but those lines are not asked for
        // again.
        lines.borrow_mut().push(entry(6, "other"));
        cx.executor()
            .advance_clock(Duration::from_millis(CONSOLE_POLL_MS));
        cx.run_until_parked();
        console.read_with(cx, |console, _| {
            assert_eq!(console.last_seq, 6);
            assert_eq!(console.entries.len(), 3);
        });
    }

    #[gpui::test]
    fn keeps_the_newest_500_lines(cx: &mut TestAppContext) {
        let lines = Rc::new(RefCell::new(
            (1..=520).map(|seq| entry(seq, "mine")).collect::<Vec<_>>(),
        ));
        let console = console(lines, Rc::default(), cx);
        cx.run_until_parked();
        console.read_with(cx, |console, _| {
            assert_eq!(console.entries.len(), MAX_CONSOLE_LINES);
            assert_eq!(console.entries[0].seq, 21);
            assert_eq!(console.list.item_count(), MAX_CONSOLE_LINES);
        });
    }

    #[gpui::test]
    fn clear_empties_the_engines_console_and_this_one(cx: &mut TestAppContext) {
        let lines = Rc::new(RefCell::new(vec![entry(1, "mine"), entry(2, "mine")]));
        let console = console(lines.clone(), Rc::default(), cx);
        cx.run_until_parked();
        console.update(cx, |console, cx| console.clear(cx));
        assert!(lines.borrow().is_empty());
        console.read_with(cx, |console, _| {
            assert!(console.entries.is_empty());
            assert_eq!(console.list.item_count(), 0);
            // Lines already seen are not asked for again.
            assert_eq!(console.last_seq, 2);
        });
    }

    #[gpui::test]
    fn new_lines_follow_within_24px_of_the_end(cx: &mut TestAppContext) {
        use gpui::{point, Modifiers, ScrollDelta, ScrollEvent, VisualTestContext};
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
        });
        let lines = Rc::new(RefCell::new(
            (1..=40).map(|seq| entry(seq, "mine")).collect::<Vec<_>>(),
        ));
        let source = lines.clone();
        let (console, cx) = cx.add_window_view(|_, cx| {
            ScriptConsole::with_source(
                "mine".into(),
                Rc::new(move |after, _| {
                    source
                        .borrow()
                        .iter()
                        .filter(|entry| entry.seq > after)
                        .cloned()
                        .collect()
                }),
                Rc::new(|_| {}),
                cx,
            )
        });
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|window, cx| window.simulate_next_frame(cx));
            }
        };
        let shown = |cx: &mut VisualTestContext, index: usize| {
            cx.debug_bounds(Box::leak(format!("console-row-{index}").into_boxed_str()))
                .is_some()
        };
        let more = |cx: &mut VisualTestContext, from: u64| {
            lines
                .borrow_mut()
                .extend((from..from + 3).map(|seq| entry(seq, "mine")));
            cx.executor()
                .advance_clock(Duration::from_millis(CONSOLE_POLL_MS));
            settle(cx);
        };
        settle(cx);
        // The newest line is in view from the start.
        assert!(shown(cx, 39) && !shown(cx, 0));

        let wheel = |cx: &mut VisualTestContext, dy: f32| {
            let at = cx
                .debug_bounds("console-row-30")
                .or_else(|| cx.debug_bounds("console-row-20"));
            let at = at.map_or(point(px(100.), px(100.)), |b| b.center());
            cx.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                modifiers: Modifiers::default(),
                ..Default::default()
            });
            settle(cx);
        };
        // A little up, under 24px: still following.
        wheel(cx, 10.);
        more(cx, 41);
        assert!(shown(cx, 42), "within 24px the view follows");

        // Well up: the view stays where the reader is.
        wheel(cx, 120.);
        more(cx, 44);
        assert!(!shown(cx, 45), "scrolled up the view stays");
        console.read_with(cx, |console, _| assert_eq!(console.entries.len(), 46));
    }
}
