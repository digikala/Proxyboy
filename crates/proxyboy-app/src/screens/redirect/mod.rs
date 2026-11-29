//! `RedirectScreen` of `src/features/redirect/RedirectScreen.tsx`: the rule screen of
//! Redirects. Matching requests go to another scheme, host, port, path or query. The
//! editor is the matcher, "Send it to" (`send_it_to.rs`) and "Try it on a captured flow"
//! (`try_it.rs`); the rail lists the flows last sent elsewhere.
//!
//! Mounted while Redirects is shown (`window.use_keyed_state`), as React mounts it.

mod send_it_to;
mod try_it;

use std::rc::Rc;

use gpui::{prelude::*, App, Context, Entity, SharedString, Subscription, Task, Window};
use proxyboy_core::rules::RedirectRule;

use crate::commands::Stores;
use crate::screens::rules::{
    last_flows, matcher_fields, plural, rule_screen, specs, RowLines, RuleBase as _, RuleEditor,
    RuleScreenProps, Run,
};
use proxyboy_logic::redirect_parts::{normalize_redirect, redirect_problem};
use proxyboy_logic::tools::redirect_target;

use send_it_to::SendItTo;
use try_it::TryIt;

/// The screen for the frame, kept while Redirects is shown.
pub fn screen(stores: &Stores, window: &mut Window, cx: &mut App) -> Entity<RedirectScreen> {
    let stores = Stores::new(&stores.ui, &stores.app, &stores.flows);
    window.use_keyed_state("redirect-screen", cx, move |window, cx| {
        RedirectScreen::new(&stores, window, cx)
    })
}

/// What RedirectScreen.tsx hands `RuleScreen`.
fn props() -> RuleScreenProps<RedirectRule> {
    RuleScreenProps {
        title: "Redirects",
        description: "Matching requests go to a different server. The app never knows.",
        noun: "redirect",
        command: "redirect <url> → <host>",
        counted: "sent",
        row: Rc::new(|rule, _| RowLines {
            matches: rule.matcher.url.clone().into(),
            target: redirect_target(rule).into(),
            state: None,
        }),
        heading: Rc::new(|rule, t| {
            let url = if rule.matcher.url.is_empty() {
                "new redirect".to_string()
            } else {
                rule.matcher.url.clone()
            };
            vec![
                Run::plain(format!("{url} ")),
                Run::colored("→", t.faint),
                Run::plain(format!(" {}", redirect_target(&normalize_redirect(rule)))),
            ]
        }),
        chip: None,
        rail_width: 300.,
    }
}

pub struct RedirectScreen {
    editor: Entity<RuleEditor<RedirectRule>>,
    send_it_to: Entity<SendItTo>,
    try_it: Entity<TryIt>,
    _subscriptions: Vec<Subscription>,
}

impl RedirectScreen {
    fn new(stores: &Stores, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| {
            RuleEditor::new(specs::REDIRECT, stores, cx)
                .validate(|rule, _| redirect_problem(rule).map(String::from))
                // The host field is split on blur, but ⌘S may come while it still has the
                // focus.
                .prepare(|rule, _| Task::ready(Ok(normalize_redirect(&rule))))
        });
        let send_it_to = cx.new(|cx| SendItTo::new(editor.clone(), window, cx));
        let try_it = cx.new(|cx| TryIt::new(editor.clone(), stores.flows.clone(), window, cx));
        Self {
            _subscriptions: vec![cx.observe(&editor, |_, _, cx| cx.notify())],
            editor,
            send_it_to,
            try_it,
        }
    }
}

/// "3 redirects on · 12 flows sent elsewhere"
fn status(editor: &RuleEditor<RedirectRule>, cx: &App) -> String {
    let live: Vec<&RedirectRule> = if editor.tool_enabled(cx) {
        editor
            .rules(cx)
            .iter()
            .filter(|rule| rule.enabled)
            .collect()
    } else {
        Vec::new()
    };
    let stats = editor.stats().read(cx);
    let sent: usize = live.iter().map(|rule| stats.stat(rule.id()).count).sum();
    format!(
        "{} on · {} sent elsewhere",
        plural(live.len(), "redirect", "redirects"),
        plural(sent, "flow", "flows")
    )
}

impl Render for RedirectScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let status = status(editor, cx);
        let draft = editor.draft().cloned();
        let ui = editor.ui().clone();
        let last = draft.as_ref().map(|draft| {
            if editor.is_new() {
                Vec::new()
            } else {
                editor.stats().read(cx).stat(draft.id()).last.clone()
            }
        });

        let mut screen = rule_screen(&self.editor, props()).status(status);
        if let Some(flows) = last {
            screen = screen.rail(
                last_flows(
                    "Last sent elsewhere",
                    flows,
                    |flow| SharedString::from(flow.path.clone()),
                    &ui,
                )
                .note_tagged(
                    "Capture lists them under the address the app asked for, tagged",
                    "redirect",
                ),
            );
        }
        if draft.is_some() {
            screen = screen
                .child(
                    matcher_fields(
                        "redirect-matcher",
                        &self.editor,
                        |rule| &rule.matcher,
                        |rule, matcher| rule.matcher = matcher,
                    )
                    .hint(
                        "Ending in /* moves everything below that path and keeps the rest of it.",
                    ),
                )
                .child(self.send_it_to.clone())
                .child(self.try_it.clone());
        }
        screen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::rules::editor::tests::{redirect, save_through, stores};
    use crate::screens::rules::stats::tests::flow;
    use crate::screens::rules::stats::STEADY;
    use gpui::{div, Modifiers, TestAppContext, VisualTestContext};
    use gpui_component::select::SelectEvent;
    use proxyboy_core::flow::FlowEvent;
    use std::time::Duration;

    /// The frame's part: the `Window` context, where ⌘S is bound.
    struct Harness {
        frame: gpui::FocusHandle,
        screen: Entity<RedirectScreen>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Window")
                .track_focus(&self.frame)
                .size_full()
                .flex()
                .flex_col()
                .child(self.screen.clone())
        }
    }

    fn setup(
        cx: &mut TestAppContext,
        flows: Vec<proxyboy_core::FlowSummary>,
    ) -> (Entity<RedirectScreen>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::apply(
                crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
                cx,
            );
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let stores = stores(cx, vec![redirect("a", "a.test/*")]);
        stores.flows.update(cx, |f, _| {
            f.apply(vec![FlowEvent::Upsert { flows }]);
        });
        // Under gpui-component's Root, as main.rs opens the window: Tab is bound there.
        let mut made = None;
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let screen = cx.new(|cx| RedirectScreen::new(&stores, window, cx));
            made = Some(screen.clone());
            let harness = cx.new(|cx| Harness {
                frame: cx.focus_handle(),
                screen,
            });
            gpui_component::Root::new(harness, window, cx)
        });
        let screen = made.expect("made with the window");
        // Focus and blur are only heard in an active window.
        cx.update(|window, _| window.activate_window());
        let editor = screen.read_with(cx, |screen, _| screen.editor.clone());
        save_through(&editor, &stores, Rc::default(), cx);
        cx.run_until_parked();
        (screen, cx)
    }

    fn draft(screen: &Entity<RedirectScreen>, cx: &mut VisualTestContext) -> RedirectRule {
        screen.read_with(cx, |screen, cx| {
            screen.editor.read(cx).draft().unwrap().clone()
        })
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect("on screen").center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    fn sent(
        screen: &Entity<RedirectScreen>,
        cx: &mut VisualTestContext,
    ) -> Option<Result<String, String>> {
        let try_it = screen.read_with(cx, |screen, _| screen.try_it.clone());
        try_it.read_with(cx, |try_it, _| try_it.shown_sent())
    }

    #[gpui::test]
    fn a_url_in_the_host_field_is_split_over_the_empty_fields_on_blur(cx: &mut TestAppContext) {
        let (screen, cx) = setup(cx, Vec::new());
        click(cx, "leaves-host");
        cx.simulate_keystrokes("cmd-a backspace");
        cx.simulate_input("https://staging.test:8443/v2?x=1");
        cx.run_until_parked();
        assert_eq!(
            draft(&screen, cx).to_host,
            "https://staging.test:8443/v2?x=1"
        );
        // Into another field: the host field lets go and splits.
        click(cx, "leaves-path");
        let rule = draft(&screen, cx);
        assert_eq!(
            (
                rule.to_scheme.as_str(),
                rule.to_host.as_str(),
                rule.to_port,
                rule.to_path.as_str(),
                rule.to_query.as_str()
            ),
            ("https", "staging.test", Some(8443), "/v2", "x=1")
        );
    }

    #[gpui::test]
    fn the_port_field_keeps_digits_and_the_box_keeps_the_host_header(cx: &mut TestAppContext) {
        let (screen, cx) = setup(cx, Vec::new());
        click(cx, "leaves-port");
        cx.simulate_input("80a8");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).to_port, Some(808));
        cx.simulate_input("99");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).to_port, Some(65535));

        assert!(!draft(&screen, cx).preserve_host);
        click(cx, "preserve-host");
        assert!(draft(&screen, cx).preserve_host);
    }

    #[gpui::test]
    fn save_with_the_focus_in_the_host_field_saves_it_split(cx: &mut TestAppContext) {
        let (screen, cx) = setup(cx, Vec::new());
        click(cx, "leaves-host");
        cx.simulate_keystrokes("cmd-a backspace");
        cx.simulate_input(" http://x.test/v2 ");
        cx.simulate_keystrokes("cmd-s");
        cx.run_until_parked();
        let saved = screen.read_with(cx, |screen, cx| screen.editor.read(cx).rules(cx)[0].clone());
        assert_eq!(
            (
                saved.to_scheme.as_str(),
                saved.to_host.as_str(),
                saved.to_path.as_str()
            ),
            ("http", "x.test", "/v2")
        );
    }

    #[gpui::test]
    fn try_it_asks_the_engine_once_the_fields_rest(cx: &mut TestAppContext) {
        let (screen, cx) = setup(
            cx,
            vec![
                flow(1, "GET", "https://a.test/v1/users?page=2", &[]),
                flow(2, "GET", "https://a.test/v1/cart", &[]),
                flow(3, "GET", "https://b.test/", &[]),
            ],
        );
        cx.executor().advance_clock(DEBOUNCE_FOR_TESTS);
        cx.run_until_parked();
        // The newest matching flow, sent to the redirect's host.
        assert_eq!(
            sent(&screen, cx),
            Some(Ok("https://localhost/v1/cart".into()))
        );
        assert!(cx.debug_bounds("try-it-flow").is_some());

        // A change is asked about once the fields rest; until then the old answer stays.
        let editor = screen.read_with(cx, |screen, _| screen.editor.clone());
        editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.to_scheme = "HTTP".into(), cx)
        });
        cx.executor().advance_clock(Duration::from_millis(100));
        assert_eq!(
            sent(&screen, cx),
            Some(Ok("https://localhost/v1/cart".into()))
        );
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert_eq!(
            sent(&screen, cx),
            Some(Ok("http://localhost/v1/cart".into()))
        );

        // Another flow picked: its answer, not the other's.
        let try_it = screen.read_with(cx, |screen, _| screen.try_it.clone());
        let select = try_it.read_with(cx, |try_it, _| try_it.select.clone());
        select.update(cx, |_, cx| cx.emit(SelectEvent::Confirm(Some("1".into()))));
        cx.run_until_parked();
        assert_eq!(sent(&screen, cx), None);
        cx.executor().advance_clock(DEBOUNCE_FOR_TESTS);
        cx.run_until_parked();
        assert_eq!(
            sent(&screen, cx),
            Some(Ok("http://localhost/v1/users?page=2".into()))
        );
    }

    #[gpui::test]
    fn try_it_says_so_when_no_flow_matches(cx: &mut TestAppContext) {
        let (screen, cx) = setup(cx, vec![flow(1, "GET", "https://b.test/", &[])]);
        cx.executor().advance_clock(STEADY);
        cx.run_until_parked();
        assert_eq!(sent(&screen, cx), None);
        assert!(cx.debug_bounds("try-it-flow").is_none());
        assert!(cx.debug_bounds("try-it-sent").is_none());
    }

    #[gpui::test]
    fn the_host_field_splits_its_url_as_the_window_loses_the_focus(cx: &mut TestAppContext) {
        let (screen, cx) = setup(cx, Vec::new());
        click(cx, "leaves-host");
        cx.simulate_keystrokes("cmd-a backspace");
        cx.simulate_input("https://staging.test/v2");
        cx.run_until_parked();
        assert_eq!(draft(&screen, cx).to_host, "https://staging.test/v2");
        // Another app is chosen; the field keeps the focus within the window.
        cx.deactivate_window();
        cx.run_until_parked();
        let rule = draft(&screen, cx);
        assert_eq!(
            (rule.to_host.as_str(), rule.to_path.as_str()),
            ("staging.test", "/v2")
        );
    }

    #[gpui::test]
    fn tab_goes_from_the_fields_of_the_match_through_the_parts_to_the_picker(
        cx: &mut TestAppContext,
    ) {
        let (screen, cx) = setup(cx, vec![flow(1, "GET", "https://a.test/v1", &[])]);
        cx.executor().advance_clock(DEBOUNCE_FOR_TESTS);
        cx.run_until_parked();
        let mut stops =
            screen.read_with(cx, |screen, cx| screen.send_it_to.read(cx).field_focus(cx));
        let picker = screen.read_with(cx, |screen, cx| {
            gpui::Focusable::focus_handle(screen.try_it.read(cx).select.read(cx), cx)
        });
        stops.push(picker);
        let names = ["scheme", "host", "port", "path", "query", "picker"];
        click(cx, "matcher-url");
        let mut seen = Vec::new();
        for _ in 0..12 {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            let at = cx.update(|window, _| stops.iter().position(|stop| stop.is_focused(window)));
            seen.push(at.map_or("-", |at| names[at]));
        }
        // URL, then Match, the subpath box and the test field; then the five parts, the
        // Host-header box and the picker.
        assert_eq!(
            &seen[..10],
            ["-", "-", "-", "scheme", "host", "port", "path", "query", "-", "picker"]
        );
    }

    #[gpui::test]
    fn a_column_header_wraps_where_its_column_is_narrow(cx: &mut TestAppContext) {
        let (_, cx) = setup(cx, Vec::new());
        let height = |cx: &mut VisualTestContext| {
            cx.debug_bounds("header-Leaves as (empty keeps it)")
                .unwrap()
                .size
                .height
        };
        let one_line = height(cx);
        cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(700.)));
        cx.run_until_parked();
        assert!(height(cx) > one_line, "{:?} vs {one_line:?}", height(cx));
    }

    const DEBOUNCE_FOR_TESTS: Duration = Duration::from_millis(250);
}
