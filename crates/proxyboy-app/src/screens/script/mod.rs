//! The Scripting screen: `src/features/scripting/ScriptingScreen.tsx` on the rule-screen
//! scaffold (`screens::rules`), with `ScriptConsole.tsx` (`console`) and
//! `ScriptReference.tsx` (`reference`) beside it.
//!
//! The editor's text is the draft's `code`. The code view and the console belong to the
//! rule shown and are made again for another rule, as React keys them by `draft.id`: the
//! editor's undo history and the console's lines do not carry over.

mod console;
mod parts;
mod reference;

use std::rc::Rc;

use gpui::{div, prelude::*, px, App, Context, Entity, SharedString, Subscription, Window};
use proxyboy_core::rules::ScriptRule;

use self::console::ScriptConsole;
use self::parts::{functions, runs_on_response, validate, when};
use self::reference::script_reference;
use super::rules::{
    matcher_fields, plural, rule_screen, specs, RowLines, RuleBase as _, RuleEditor,
    RuleScreenProps, Run,
};
use crate::actions::Save;
use crate::assets;
use crate::commands::Stores;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::code_view::{CodeView, CodeViewEvent, CodeViewOptions};
use crate::widgets::card::card;
use crate::widgets::checkbox::checkbox;
use proxyboy_logic::format::BodyLanguage;
use proxyboy_logic::tools::has_name;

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
    _subscription: Subscription,
}

pub struct ScriptingScreen {
    editor: Entity<RuleEditor<ScriptRule>>,
    shown: Option<Shown>,
    _subscriptions: Vec<Subscription>,
}

fn props() -> RuleScreenProps<ScriptRule> {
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
        rail_width: 300.,
    }
}

impl ScriptingScreen {
    fn new(stores: &Stores, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            RuleEditor::new(specs::SCRIPT, stores, cx).validate(|rule, _| validate(rule))
        });
        let _subscriptions =
            vec![cx.observe_in(&editor, window, |this, _, window, cx| this.sync(window, cx))];
        let mut this = Self {
            editor,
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
                        },
                        window,
                        cx,
                    )
                });
                code.update(cx, |code, cx| {
                    code.set_content(&draft.code, BodyLanguage::Javascript, window, cx)
                });
                let editor = self.editor.clone();
                let _subscription = cx.subscribe(&code, move |_, _, event: &CodeViewEvent, cx| {
                    let CodeViewEvent::Changed(text) = event;
                    editor.update(cx, |editor, cx| {
                        if editor.draft().is_some_and(|draft| draft.code != *text) {
                            let text = text.clone();
                            editor.edit(|rule| rule.code = text, cx);
                        }
                    });
                });
                let rule_id = draft.id.clone();
                self.shown = Some(Shown {
                    id: draft.id,
                    code,
                    console: cx.new(|cx| ScriptConsole::new(rule_id, cx)),
                    _subscription,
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

        let mut screen = rule_screen(&self.editor, props())
            .status(status)
            .rail(script_reference(&t));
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
                        div()
                            .debug_selector(|| "script-code".into())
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
    use proxyboy_core::script::{Phase, ScriptLogEntry};
    use proxyboy_core::Rules;
    use std::cell::RefCell;

    use super::console::TestLogs;

    fn script(id: &str, url: &str, code: &str) -> ScriptRule {
        ScriptRule {
            run_on_request: true,
            run_on_response: false,
            code: code.into(),
            matcher: proxyboy_core::rules::matcher::Matcher {
                url: url.into(),
                ..proxyboy_logic::drafts::new_script_rule(id.into()).matcher
            },
            ..proxyboy_logic::drafts::new_script_rule(id.into())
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
    }

    impl Render for Harness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.frame)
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
        let cleared = logs.clone();
        cx.update(|cx| {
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
                scripts: vec![
                    script("a", "*://a.test/*", "// a\n"),
                    script("b", "*://b.test/*", "// b\n"),
                ],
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
}
