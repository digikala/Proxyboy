//! The Scripting screen: `src/features/scripting/ScriptingScreen.tsx` on the rule-screen
//! scaffold (`screens::rules`), with `ScriptConsole.tsx` (`console`) and
//! `ScriptReference.tsx` (`reference`) beside it. The rail shows the reference or, by
//! its toggle or the `store` command, the script store (`store`, new in 0.1.1).
//!
//! The editor's text is the draft's `code`. The code view and the console belong to the
//! rule shown and are made again for another rule, as React keys them by `draft.id`: the
//! editor's undo history and the console's lines do not carry over.

mod completion;
mod console;
mod parts;
mod reference;
mod store;

use std::rc::Rc;

use gpui::{div, prelude::*, px, App, Context, Entity, SharedString, Subscription, Window};
use reroute_core::rules::ScriptRule;

use self::console::ScriptConsole;
use self::parts::{functions, runs_on_response, validate, when};
use self::reference::script_reference;
use self::store::StorePanel;
use super::rules::{
    matcher_fields, plural, rule_screen, specs, RowLines, RuleBase as _, RuleEditor,
    RuleScreenProps, Run,
};
use crate::actions::Save;
use crate::assets;
use crate::commands::Stores;
use crate::model::ui::Ui;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::code_view::{CodeView, CodeViewEvent, CodeViewOptions};
use crate::widgets::card::card;
use crate::widgets::checkbox::checkbox;
use crate::widgets::segmented::{segmented, SegmentedOption};
use reroute_logic::format::BodyLanguage;
use reroute_logic::store_parts::key_count;
use reroute_logic::tools::has_name;

/// Ctrl+Space in the script editor (`completion`).
pub use self::completion::bindings as completion_bindings;

/// The screen for the frame, kept while it is shown.
pub fn screen(stores: &Stores, window: &mut Window, cx: &mut App) -> Entity<ScriptingScreen> {
    let stores = Stores::new(&stores.ui, &stores.app, &stores.flows);
    window.use_keyed_state("script-screen", cx, move |window, cx| {
        ScriptingScreen::new(&stores, window, cx)
    })
}

/// What belongs to the rule shown (`key={draft.id}`).
struct Shown {
    id: String,
    code: Entity<CodeView>,
    console: Entity<ScriptConsole>,
    _subscriptions: [Subscription; 2],
}

pub struct ScriptingScreen {
    editor: Entity<RuleEditor<ScriptRule>>,
    ui: Entity<Ui>,
    store: Entity<StorePanel>,
    shown: Option<Shown>,
    _subscriptions: Vec<Subscription>,
}

/// How wide the rail may get with the reference, and with the store's table.
const RAIL_WIDTH: f32 = 300.;
const STORE_RAIL_WIDTH: f32 = 560.;

fn props(store_open: bool) -> RuleScreenProps<ScriptRule> {
    RuleScreenProps {
        title: "Scripting",
        description:
            "JavaScript that changes a request on the way out, or the response on the way back.",
        noun: "script",
        command: "script <url>",
        counted: "runs",
        row: Rc::new(|rule, _| RowLines {
            matches: rule.matcher.url.clone().into(),
            target: if has_name(&rule.name) {
                format!("{} · {}", rule.name.trim(), when(rule)).into()
            } else {
                when(rule).into()
            },
            state: None,
        }),
        heading: Rc::new(|rule, _| {
            vec![Run::plain(if rule.matcher.url.is_empty() {
                "new script".to_string()
            } else {
                rule.matcher.url.clone()
            })]
        }),
        chip: None,
        rail_width: if store_open {
            STORE_RAIL_WIDTH
        } else {
            RAIL_WIDTH
        },
    }
}

/// The rail's toggle: the reference, or the store.
fn rail_toggle(ui: &Entity<Ui>, store_open: bool) -> impl IntoElement {
    let ui = ui.clone();
    // In a row, so the box is the toggle's own width.
    div().flex().child(
        div().debug_selector(|| "script-rail-toggle".into()).child(
            segmented(
                "script-rail-toggle",
                vec![
                    SegmentedOption::new(false, "Reference"),
                    SegmentedOption::new(true, "Store"),
                ],
                store_open,
                "Beside the script",
            )
            .small(true)
            .on_change(move |open, _, cx| ui.update(cx, |ui, cx| ui.set_store_open(*open, cx))),
        ),
    )
}

impl ScriptingScreen {
    fn new(stores: &Stores, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            RuleEditor::new(specs::SCRIPT, stores, cx).validate(|rule, _| validate(rule))
        });
        let ui = stores.ui.clone();
        let store = cx.new(|cx| StorePanel::new(ui.clone(), window, cx));
        let _subscriptions = vec![
            cx.observe_in(&editor, window, |this, _, window, cx| this.sync(window, cx)),
            cx.observe(&ui, |_, _, cx| cx.notify()),
            cx.observe(&store, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            editor,
            ui,
            store,
            shown: None,
            _subscriptions,
        };
        this.sync(window, cx);
        this
    }

    /// The code view and console follow the draft: made again for another rule, and the
    /// editor shows the draft's code when it changed elsewhere (discarded edits).
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.editor.read(cx).draft().cloned() else {
            self.shown = None;
            cx.notify();
            return;
        };
        match &self.shown {
            Some(shown) if shown.id == draft.id => {
                shown.code.update(cx, |code, cx| {
                    code.set_content(&draft.code, BodyLanguage::Javascript, window, cx)
                });
            }
            _ => {
                let code = cx.new(|cx| {
                    CodeView::new(
                        CodeViewOptions {
                            language: BodyLanguage::Javascript,
                            editable: true,
                            wrap: false,
                            owns_find: false,
                            passes_escape: false,
                        },
                        window,
                        cx,
                    )
                });
                code.update(cx, |code, cx| {
                    code.set_content(&draft.code, BodyLanguage::Javascript, window, cx)
                });
                let editor = self.editor.clone();
                let changed = cx.subscribe(&code, move |_, _, event: &CodeViewEvent, cx| {
                    let CodeViewEvent::Changed(text) = event;
                    editor.update(cx, |editor, cx| {
                        if editor.draft().is_some_and(|draft| draft.code != *text) {
                            let text = text.clone();
                            editor.edit(|rule| rule.code = text, cx);
                        }
                    });
                });
                let completions = completion::attach(&code.read(cx).editor().clone(), cx);
                let rule_id = draft.id.clone();
                self.shown = Some(Shown {
                    id: draft.id,
                    code,
                    console: cx.new(|cx| ScriptConsole::new(rule_id, cx)),
                    _subscriptions: [changed, completions],
                });
            }
        }
        cx.notify();
    }
}

/// `Tick`: a tick on the matcher's row, centred on its 30px fields.
fn tick(
    id: &'static str,
    label: &'static str,
    checked: bool,
    disabled: bool,
    editor: &Entity<RuleEditor<ScriptRule>>,
    set: fn(&mut ScriptRule, bool),
    t: &Tokens,
) -> impl IntoElement {
    let editor = editor.clone();
    div()
        .debug_selector(move || id.into())
        .flex()
        .h(px(30.))
        .items_center()
        .child(
            checkbox(id, checked)
                .disabled(disabled)
                .aria_label(label)
                .child(div().text_color(t.muted).child(label))
                .on_change(move |on, _, cx| {
                    let on = *on;
                    editor.update(cx, |editor, cx| editor.edit(|rule| set(rule, on), cx));
                }),
        )
}

impl Render for ScriptingScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (draft, dirty, status) = {
            let editor = self.editor.read(cx);
            let on: Vec<&ScriptRule> = if editor.tool_enabled(cx) {
                editor
                    .rules(cx)
                    .iter()
                    .filter(|rule| rule.enabled)
                    .collect()
            } else {
                Vec::new()
            };
            let stats = editor.stats().read(cx);
            let changed: usize = on.iter().map(|rule| stats.stat(rule.id()).count).sum();
            (
                editor.draft().cloned(),
                editor.dirty(cx),
                format!(
                    "{} on · {} changed",
                    plural(on.len(), "script", "scripts"),
                    plural(changed, "flow", "flows")
                ),
            )
        };

        let store_open = self.ui.read(cx).store_open;
        let status = if store_open {
            format!("{status} · {}", key_count(self.store.read(cx).len()))
        } else {
            status
        };
        let rail = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(rail_toggle(&self.ui, store_open))
            .map(|this| {
                if store_open {
                    this.child(self.store.clone()).into_any_element()
                } else {
                    this.child(script_reference(&t)).into_any_element()
                }
            });
        let mut screen = rule_screen(&self.editor, props(store_open))
            .status(status)
            .rail(rail)
            .rail_always(store_open);
        let (Some(draft), Some(shown)) = (draft, &self.shown) else {
            return screen;
        };
        let editor = &self.editor;

        let request = tick(
            "script-request",
            "Request",
            draft.run_on_request,
            false,
            editor,
            |rule, on| rule.run_on_request = on,
            &t,
        );
        let response = tick(
            "script-response",
            "Response",
            runs_on_response(&draft),
            draft.answer_without_server,
            editor,
            |rule, on| rule.run_on_response = on,
            &t,
        );
        let hint = {
            let editor = editor.clone();
            let label = "Answer without the server";
            // `flex flex-wrap items-center gap-x-3 gap-y-1`
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(4.))
                .child(
                    div().debug_selector(|| "script-no-server".into()).child(
                        checkbox("script-no-server", draft.answer_without_server)
                            .aria_label(label)
                            .child(div().text_color(t.muted).child(label))
                            .on_change(move |on, _, cx| {
                                let on = *on;
                                editor.update(cx, |editor, cx| {
                                    editor.edit(|rule| rule.answer_without_server = on, cx)
                                });
                            }),
                    ),
                )
                .when(draft.answer_without_server, |this| {
                    this.child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.faint)
                            .child("The server is not asked; onResponse starts from an empty 200."),
                    )
                })
        };
        screen = screen.child(
            matcher_fields(
                "matcher-script",
                editor,
                |rule: &ScriptRule| &rule.matcher,
                |rule, matcher| rule.matcher = matcher,
            )
            .caption(None)
            .extra(request)
            .extra(response)
            .hint(hint),
        );

        let name = if has_name(&draft.name) {
            draft.name.trim().to_string()
        } else {
            "script".to_string()
        };
        screen
            .child(
                // `Card className="overflow-hidden"`
                card(&t)
                    .overflow_hidden()
                    .child(
                        // `flex items-center gap-3 border-b border-line px-3 py-2 font-mono
                        // text-[12px]`
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .border_b_1()
                            .border_color(t.line)
                            .px(px(12.))
                            .py(px(8.))
                            .font_family(assets::MONO)
                            .text_size(px(12.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(format!("{name}.js"))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .text_color(t.faint)
                                    .child(functions(&draft)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .ml_auto()
                                    .text_size(px(11.))
                                    .text_color(t.faint)
                                    .child(if dirty { "unsaved" } else { "saved" }),
                            ),
                    )
                    // A taller line than CodeMirror's own, as drawn; the gutter follows
                    // the same height.
                    .child(
                        completion::menu_keys(div(), shown.code.read(cx).editor())
                            .debug_selector(|| "script-code".into())
                            .key_context(completion::CONTEXT)
                            .h(px(356.))
                            // ⌘S in the editor is its own (`onSaveRequest`): it saves
                            // whether or not anything changed, so a saved rule that
                            // fails the check says why; and the screen's ⌘S, which
                            // saves only edits, does not run as well.
                            .on_action({
                                let editor = self.editor.clone();
                                move |_: &Save, _, cx| {
                                    editor.update(cx, |editor, cx| editor.save(cx).detach())
                                }
                            })
                            .child(shown.code.clone()),
                    ),
            )
            .child(shown.console.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::AppModel;
    use crate::model::flows::Flows;
    use crate::model::ui::Ui;
    use gpui::{FocusHandle, Modifiers, TestAppContext, VisualTestContext};
    use reroute_core::script::{Phase, ScriptLogEntry};
    use reroute_core::Rules;
    use std::cell::RefCell;

    use super::console::TestLogs;

    fn script(id: &str, url: &str, code: &str) -> ScriptRule {
        ScriptRule {
            run_on_request: true,
            run_on_response: false,
            code: code.into(),
            matcher: reroute_core::rules::matcher::Matcher {
                url: url.into(),
                ..reroute_logic::drafts::new_script_rule(id.into()).matcher
            },
            ..reroute_logic::drafts::new_script_rule(id.into())
        }
    }

    fn line(seq: u64, rule_id: &str, message: &str) -> ScriptLogEntry {
        ScriptLogEntry {
            seq,
            time: 0,
            level: "log".into(),
            rule_id: rule_id.into(),
            rule_name: String::new(),
            phase: Phase::Response,
            url: "https://api.test/a?b=1".into(),
            message: message.into(),
        }
    }

    /// The frame's part: the `Window` context, and the screen in it.
    struct Harness {
        stores: Stores,
        frame: FocusHandle,
        screen: Option<Entity<ScriptingScreen>>,
        /// How often the window's Back (Esc) ran.
        backs: usize,
    }

    impl Render for Harness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.frame)
                .on_action(cx.listener(|this, _: &crate::actions::Back, _, _| this.backs += 1))
                .size_full()
                .flex()
                .flex_col()
                .child({
                    let screen = screen(&self.stores, window, cx);
                    self.screen = Some(screen.clone());
                    screen
                })
        }
    }

    fn setup(
        cx: &mut TestAppContext,
        logs: Rc<RefCell<Vec<ScriptLogEntry>>>,
    ) -> (Entity<Harness>, Stores, &mut VisualTestContext) {
        setup_with(
            cx,
            logs,
            vec![
                script("a", "*://a.test/*", "// a\n"),
                script("b", "*://b.test/*", "// b\n"),
            ],
        )
    }

    fn setup_with(
        cx: &mut TestAppContext,
        logs: Rc<RefCell<Vec<ScriptLogEntry>>>,
        scripts: Vec<ScriptRule>,
    ) -> (Entity<Harness>, Stores, &mut VisualTestContext) {
        let cleared = logs.clone();
        cx.update(|cx| {
            use reroute_logic::mock_traffic::{Mock, MockOptions};
            let mock = Mock::new(
                MockOptions {
                    quiet: true,
                    ..MockOptions::default()
                },
                1_700_000_000_000,
            );
            cx.set_global(crate::bridge::test_host(std::sync::Arc::new(mock)));
            crate::model::store::init(cx);
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
            cx.set_global(TestLogs(
                Rc::new(move |after, _| {
                    logs.borrow()
                        .iter()
                        .filter(|line| line.seq > after)
                        .cloned()
                        .collect()
                }),
                Rc::new(move |_| cleared.borrow_mut().clear()),
            ));
        });
        let ui = cx.new(Ui::new);
        let app = cx.new(|_| AppModel {
            rules: Some(Rules {
                scripts,
                ..Rules::default()
            }),
            ..AppModel::default()
        });
        let flows = cx.new(|_| Flows::default());
        let stores = Stores::new(&ui, &app, &flows);
        let for_view = Stores::new(&ui, &app, &flows);
        let (harness, cx) = cx.add_window_view(|_, cx| Harness {
            stores: for_view,
            frame: cx.focus_handle(),
            screen: None,
            backs: 0,
        });
        cx.simulate_resize(gpui::size(px(1440.), px(1400.)));
        cx.run_until_parked();
        (harness, stores, cx)
    }

    fn the_screen(
        harness: &Entity<Harness>,
        cx: &mut VisualTestContext,
    ) -> Entity<ScriptingScreen> {
        harness.read_with(cx, |harness, _| harness.screen.clone().expect("rendered"))
    }

    fn draft(screen: &Entity<ScriptingScreen>, cx: &mut VisualTestContext) -> ScriptRule {
        screen.read_with(cx, |screen, cx| {
            screen.editor.read(cx).draft().cloned().expect("a draft")
        })
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect("on screen").center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_ticks_edit_the_draft_and_no_server_runs_the_response(cx: &mut TestAppContext) {
        let (harness, _, cx) = setup(cx, Rc::default());
        let screen = the_screen(&harness, cx);
        assert_eq!(draft(&screen, cx).id, "a");

        click(cx, "script-response");
        assert!(draft(&screen, cx).run_on_response);
        click(cx, "script-request");
        assert!(!draft(&screen, cx).run_on_request);
        click(cx, "script-response");
        assert!(!draft(&screen, cx).run_on_response);

        // Without the server the response function runs, and its tick cannot be undone.
        click(cx, "script-no-server");
        let rule = draft(&screen, cx);
        assert!(rule.answer_without_server && runs_on_response(&rule));
        click(cx, "script-response");
        assert!(!draft(&screen, cx).run_on_response);
        assert_eq!(functions(&draft(&screen, cx)), "onResponse");
        assert!(screen.read_with(cx, |screen, cx| screen.editor.read(cx).dirty(cx)));
    }

    #[gpui::test]
    fn typing_edits_the_code_and_discard_puts_it_back(cx: &mut TestAppContext) {
        let (harness, _, cx) = setup(cx, Rc::default());
        let screen = the_screen(&harness, cx);
        let code = screen.read_with(cx, |screen, _| screen.shown.as_ref().unwrap().code.clone());
        let text = |cx: &mut VisualTestContext| {
            code.read_with(cx, |code, cx| code.editor().read(cx).value().to_string())
        };
        assert_eq!(text(cx), "// a\n");

        click(cx, "script-code");
        cx.simulate_input("x");
        cx.run_until_parked();
        let typed = draft(&screen, cx).code;
        assert!(typed.contains('x') && typed != "// a\n", "{typed:?}");
        assert_eq!(text(cx), typed);
        // Escape in the editor stays in the editor (App.tsx: a code editor uses Escape).
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let in_editor = harness.update_in(cx, |_, window, cx| {
            use gpui::Focusable as _;
            code.read(cx).editor().focus_handle(cx).is_focused(window)
        });
        assert!(in_editor);
        assert!(cx.debug_bounds("script-code").is_some());

        screen.update(cx, |screen, cx| {
            screen.editor.update(cx, |editor, cx| editor.discard(cx))
        });
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).code, "// a\n");
        assert_eq!(text(cx), "// a\n");
    }

    #[gpui::test]
    fn another_rule_gets_its_own_editor_and_console(cx: &mut TestAppContext) {
        let logs = Rc::new(RefCell::new(vec![
            line(1, "a", "from a"),
            line(2, "b", "from b"),
            line(3, "a", "again a"),
        ]));
        let (harness, _, cx) = setup(cx, logs.clone());
        let screen = the_screen(&harness, cx);
        let shown = |cx: &mut VisualTestContext| {
            screen.read_with(cx, |screen, _| {
                let shown = screen.shown.as_ref().unwrap();
                (shown.code.entity_id(), shown.console.entity_id())
            })
        };
        let first = shown(cx);
        assert!(cx.debug_bounds("console-row-0").is_some());
        assert!(cx.debug_bounds("console-row-1").is_some());
        assert!(cx.debug_bounds("console-row-2").is_none());

        click(cx, "rule-row-1");
        assert_eq!(draft(&screen, cx).id, "b");
        let second = shown(cx);
        assert_ne!(first.0, second.0);
        assert_ne!(first.1, second.1);
        assert!(cx.debug_bounds("console-row-0").is_some());
        assert!(cx.debug_bounds("console-row-1").is_none());

        // Clear empties the engine's console; the empty line takes the list's place.
        click(cx, "console-clear");
        assert!(logs.borrow().is_empty());
        assert!(cx.debug_bounds("console-row-0").is_none());
    }

    #[gpui::test]
    fn save_in_the_editor_checks_a_saved_rule_too(cx: &mut TestAppContext) {
        let (harness, stores, cx) = setup(cx, Rc::default());
        let screen = the_screen(&harness, cx);
        // An agent saved the rule with nothing ticked; the draft, untouched, follows.
        stores.app.update(cx, |app, cx| {
            app.rules.as_mut().unwrap().scripts[0].run_on_request = false;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!screen.read_with(cx, |screen, cx| screen.editor.read(cx).dirty(cx)));

        click(cx, "script-code");
        cx.simulate_keystrokes("cmd-s");
        cx.run_until_parked();
        assert_eq!(
            stores.ui.read_with(cx, |ui, _| ui.toast.clone()).as_deref(),
            Some("Tick Request, Response or Answer without the server")
        );
    }

    // ---- the Store panel

    fn host_core(cx: &mut VisualTestContext) -> reroute_host::Core {
        cx.update(|_, cx| crate::bridge::host(cx).core.clone())
    }

    fn panel(screen: &Entity<ScriptingScreen>, cx: &mut VisualTestContext) -> Entity<StorePanel> {
        screen.read_with(cx, |screen, _| screen.store.clone())
    }

    fn selected_key(
        screen: &Entity<ScriptingScreen>,
        cx: &mut VisualTestContext,
    ) -> Option<String> {
        let panel = panel(screen, cx);
        panel.read_with(cx, |panel, _| panel.selected_key().map(String::from))
    }

    fn toast(stores: &Stores, cx: &mut VisualTestContext) -> Option<String> {
        stores
            .ui
            .read_with(cx, |ui, _| ui.toast.as_ref().map(|t| t.to_string()))
    }

    /// Clicks the right half of the rail's toggle: Store.
    fn open_the_store(cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds("script-rail-toggle").expect("the toggle");
        let at = gpui::point(
            bounds.origin.x + bounds.size.width * 0.75,
            bounds.center().y,
        );
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    fn set(cx: &mut VisualTestContext, key: &str, value: serde_json::Value) {
        host_core(cx).kv_set(key, value, None).unwrap();
        store_changed(cx);
    }

    /// What the bridge does when the store's signal moves.
    fn store_changed(cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            let changes = crate::model::store::signal(cx).unwrap();
            changes.update(cx, |changes, cx| changes.changed(cx));
        });
        // A store read just now is read again a moment later.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_toggle_shows_the_store_and_the_status_counts_its_keys(cx: &mut TestAppContext) {
        let (harness, stores, cx) = setup(cx, Rc::default());
        let screen = the_screen(&harness, cx);
        host_core(cx)
            .kv_set("hits", serde_json::json!(3), None)
            .unwrap();
        host_core(cx)
            .kv_set(
                "token",
                serde_json::json!("t"),
                Some(std::time::Duration::from_secs(3600)),
            )
            .unwrap();
        assert!(cx.debug_bounds("store-row-0").is_none());

        open_the_store(cx);
        assert!(stores.ui.read_with(cx, |ui, _| ui.store_open));
        assert!(cx.debug_bounds("store-row-0").is_some());
        assert!(cx.debug_bounds("store-row-1").is_some());
        assert_eq!(panel(&screen, cx).read_with(cx, |panel, _| panel.len()), 2);

        // Live: a script writes while the panel is open.
        set(cx, "session:a", serde_json::json!({"user": 1}));
        assert!(cx.debug_bounds("store-row-2").is_some());
        assert_eq!(panel(&screen, cx).read_with(cx, |panel, _| panel.len()), 3);
    }

    #[gpui::test]
    fn select_edit_and_save_a_value_with_cmd_s(cx: &mut TestAppContext) {
        let (harness, stores, cx) = setup(cx, Rc::default());
        let screen = the_screen(&harness, cx);
        host_core(cx)
            .kv_set("a", serde_json::json!(1), None)
            .unwrap();
        host_core(cx)
            .kv_set("hits", serde_json::json!(3), None)
            .unwrap();
        open_the_store(cx);

        click(cx, "store-row-1");
        assert_eq!(selected_key(&screen, cx).as_deref(), Some("hits"));
        click(cx, "store-editor");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("[4, 2]");
        cx.run_until_parked();
        cx.simulate_keystrokes("cmd-s");
        cx.run_until_parked();
        assert_eq!(
            host_core(cx).engine.kv().get("hits"),
            Some(serde_json::json!([4, 2]))
        );
        // The script was not saved instead: nothing of it changed.
        assert!(!screen.read_with(cx, |screen, cx| screen.editor.read(cx).dirty(cx)));
        assert!(toast(&stores, cx).is_none());

        // What is not JSON is said under the editor, and the store keeps its value.
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("{oops");
        cx.run_until_parked();
        click(cx, "store-save");
        let error = panel(&screen, cx).read_with(cx, |panel, _| panel.error());
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.starts_with("Not JSON: ")),
            "{error:?}"
        );
        assert!(cx.debug_bounds("store-error").is_some());
        assert_eq!(
            host_core(cx).engine.kv().get("hits"),
            Some(serde_json::json!([4, 2]))
        );
        // Typing again clears it.
        cx.simulate_input("x");
        cx.run_until_parked();
        assert!(cx.debug_bounds("store-error").is_none());
    }

    #[gpui::test]
    fn delete_drops_the_selected_key_and_clear_all_empties_the_store(cx: &mut TestAppContext) {
        let (harness, stores, cx) = setup(cx, Rc::default());
        let screen = the_screen(&harness, cx);
        for key in ["a", "b", "c"] {
            host_core(cx)
                .kv_set(key, serde_json::json!(key), None)
                .unwrap();
        }
        open_the_store(cx);
        click(cx, "store-row-1");
        click(cx, "store-delete");
        assert_eq!(host_core(cx).engine.kv().keys(""), ["a", "c"]);
        assert_eq!(selected_key(&screen, cx), None);
        assert!(cx.debug_bounds("store-row-2").is_none());

        click(cx, "store-clear");
        assert!(host_core(cx).kv_entries("").is_empty());
        assert_eq!(
            toast(&stores, cx).as_deref(),
            Some("Cleared 2 keys from the store")
        );
        assert!(cx.debug_bounds("store-empty").is_some());
        assert!(cx.debug_bounds("store-row-0").is_none());
    }

    #[gpui::test]
    fn the_commands_open_the_store_at_a_key_and_clear_it(cx: &mut TestAppContext) {
        // No script at all: the store is still shown, beside how to start.
        let (harness, stores, cx) = setup_with(cx, Rc::default(), vec![]);
        for key in (0..30).map(|n| format!("k{n:02}")) {
            host_core(cx)
                .kv_set(&key, serde_json::json!(1), None)
                .unwrap();
        }
        let run = |command, cx: &mut VisualTestContext| {
            let for_run = stores.clone();
            cx.update(|_, cx| crate::commands::run_command(command, None, &for_run, cx));
            cx.run_until_parked();
        };
        run(
            reroute_logic::command::Command::Store {
                key: Some("k25".into()),
            },
            cx,
        );
        let screen = the_screen(&harness, cx);
        assert_eq!(
            stores.ui.read_with(cx, |ui, _| (ui.view, ui.store_open)),
            (
                crate::model::ui::View::Rule(crate::model::ui::RuleToolView::Script),
                true
            )
        );
        assert_eq!(selected_key(&screen, cx).as_deref(), Some("k25"));
        assert!(stores.ui.read_with(cx, |ui, _| ui.store_request.is_none()));
        // Scrolled to it.
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("store-row-25").is_some());
        assert!(cx.debug_bounds("store-row-0").is_none());

        run(
            reroute_logic::command::Command::Store {
                key: Some("nope".into()),
            },
            cx,
        );
        assert_eq!(
            toast(&stores, cx).as_deref(),
            Some("Nothing stored under “nope”")
        );
        assert_eq!(selected_key(&screen, cx).as_deref(), Some("k25"));

        run(reroute_logic::command::Command::ClearStore, cx);
        store_changed(cx);
        assert!(host_core(cx).kv_entries("").is_empty());
        assert_eq!(
            toast(&stores, cx).as_deref(),
            Some("Cleared 30 keys from the store")
        );
        assert!(cx.debug_bounds("store-empty").is_some());
        assert_eq!(selected_key(&screen, cx), None);
        run(reroute_logic::command::Command::ClearStore, cx);
        assert_eq!(
            toast(&stores, cx).as_deref(),
            Some("The store is already empty")
        );
    }

    /// The script editor, with the caret at the end of its text.
    fn type_into_the_editor(
        harness: &Entity<Harness>,
        cx: &mut VisualTestContext,
    ) -> Entity<gpui_component::input::EditorState> {
        let screen = the_screen(harness, cx);
        let code = screen.read_with(cx, |screen, cx| {
            screen
                .shown
                .as_ref()
                .unwrap()
                .code
                .read(cx)
                .editor()
                .clone()
        });
        click(cx, "script-code");
        code.update(cx, |state, cx| {
            let end = state.text().len();
            state.set_selected_range(end..end, cx)
        });
        code
    }

    fn menu(
        code: &Entity<gpui_component::input::EditorState>,
        cx: &mut VisualTestContext,
    ) -> Option<Vec<String>> {
        code.read_with(cx, |state, _| {
            let menu = state.completion_menu_state();
            menu.open
                .then(|| menu.items.iter().map(|item| item.label.clone()).collect())
        })
    }

    fn code_text(
        code: &Entity<gpui_component::input::EditorState>,
        cx: &mut VisualTestContext,
    ) -> String {
        code.read_with(cx, |state, _| state.value().to_string())
    }

    #[gpui::test]
    fn the_script_editor_completes_the_api_as_you_type(cx: &mut TestAppContext) {
        let (harness, _, cx) = setup_with(cx, Rc::default(), vec![script("a", "*://a/*", "")]);
        let screen = the_screen(&harness, cx);
        let code = type_into_the_editor(&harness, cx);

        cx.simulate_input("reroute.sto");
        cx.run_until_parked();
        assert_eq!(menu(&code, cx), Some(vec!["store".to_string()]));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(code_text(&code, cx), "reroute.store");
        assert_eq!(menu(&code, cx), None);
        // The draft follows, as for any edit.
        assert_eq!(draft(&screen, cx).code, "reroute.store");

        // After the dot, the store's methods; Down and Tab take the second, and the caret
        // lands between its quotes.
        cx.simulate_input(".");
        cx.run_until_parked();
        let methods = menu(&code, cx).expect("open");
        assert_eq!(methods[..2], ["get".to_string(), "set".to_string()]);
        cx.simulate_keystrokes("down tab");
        cx.run_until_parked();
        assert_eq!(code_text(&code, cx), "reroute.store.set(\"\", )");
        cx.simulate_input("k");
        cx.run_until_parked();
        assert_eq!(code_text(&code, cx), "reroute.store.set(\"k\", )");
    }

    #[gpui::test]
    fn escape_closes_the_menu_and_ctrl_space_opens_it(cx: &mut TestAppContext) {
        let (harness, _, cx) = setup_with(cx, Rc::default(), vec![script("a", "*://a/*", "")]);
        let code = type_into_the_editor(&harness, cx);

        cx.simulate_input("context.s");
        cx.run_until_parked();
        assert_eq!(
            menu(&code, cx),
            Some(vec!["scriptName".to_string(), "sharedState".to_string()])
        );
        let deprecated = code.read_with(cx, |state, _| {
            state.completion_menu_state().items[1].deprecated
        });
        assert_eq!(deprecated, Some(true));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(menu(&code, cx), None);
        // The editor keeps the focus: Esc went back one step only.
        let focused = harness.update_in(cx, |_, window, cx| {
            use gpui::Focusable as _;
            code.focus_handle(cx).is_focused(window)
        });
        assert!(focused);
        assert_eq!(harness.read_with(cx, |harness, _| harness.backs), 0);
        assert_eq!(code_text(&code, cx), "context.s");

        cx.simulate_keystrokes("ctrl-space");
        cx.run_until_parked();
        assert_eq!(
            menu(&code, cx),
            Some(vec!["scriptName".to_string(), "sharedState".to_string()])
        );
        // Tab with no menu goes on to the next control, as before.
        cx.simulate_keystrokes("escape tab");
        cx.run_until_parked();
        assert_eq!(code_text(&code, cx), "context.s");
        let focused = harness.update_in(cx, |_, window, cx| {
            use gpui::Focusable as _;
            code.focus_handle(cx).is_focused(window)
        });
        assert!(!focused);
    }

    #[gpui::test]
    fn a_handler_lands_with_the_caret_in_its_body(cx: &mut TestAppContext) {
        let (harness, _, cx) = setup_with(cx, Rc::default(), vec![script("a", "*://a/*", "")]);
        let code = type_into_the_editor(&harness, cx);
        cx.simulate_input("onReq");
        cx.run_until_parked();
        assert_eq!(menu(&code, cx), Some(vec!["onRequest".to_string()]));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.simulate_input("x");
        cx.run_until_parked();
        assert_eq!(
            code_text(&code, cx),
            "async function onRequest(context, url, request) {\n  x\n  return request;\n}"
        );
    }
}
