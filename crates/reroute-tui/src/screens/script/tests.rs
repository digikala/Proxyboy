//! The Scripting panel driven as the terminal drives it: `Msg::Term` events into the
//! model, the console's polls answered as `host.rs` would, the frame drawn into a
//! `TestBackend` (ARCHITECTURE.md D10).

use super::*;
use crate::model::rules::Shown;
use crate::model::ui::{RuleToolView, View};
use crate::model::Model;
use crate::msg::{HostRequest, Msg};
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render, theme};
use crossterm::event::{KeyCode, KeyModifiers};
use reroute_core::script::{Phase, ScriptLogEntry};

fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    render(w, h, |f| crate::views::frame::draw(f, model, &t))
}

fn send(model: &mut Model, event: Event) {
    model.update(Msg::Term(event));
}

fn key(model: &mut Model, code: KeyCode) {
    send(model, press(code));
}

fn ctrl(model: &mut Model, c: char) {
    send(model, press_with(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn at(s: ScriptStop) -> Focus {
    Focus::Screen(ScreenPart::Rule(RuleStop::Script(s)))
}

fn editor(model: &Model) -> &RuleEditor<ScriptRule> {
    match &model.rules.shown {
        Some(Shown::Script(e)) => e,
        other => panic!("not Scripting: {other:?}"),
    }
}

fn draft(model: &Model) -> &ScriptRule {
    editor(model).draft.as_ref().expect("a draft")
}

fn line(seq: u64, rule_id: &str, level: &str, message: &str) -> ScriptLogEntry {
    ScriptLogEntry {
        seq,
        time: 1_700_000_000_000 + seq * 1000,
        level: level.into(),
        rule_id: rule_id.into(),
        rule_name: String::new(),
        phase: Phase::Response,
        url: "https://api.shop.example.com/v1/cart/items?page=2".into(),
        message: message.into(),
    }
}

/// The engine's console: what `GetScriptLogs(after)` answers with.
fn logs() -> Vec<ScriptLogEntry> {
    vec![
        line(1, "mock-script-cart", "log", "cart has 3 items"),
        line(2, "another-script", "log", "not this script's"),
        line(3, "mock-script-cart", "warn", "flags missing, adding them"),
        line(
            4,
            "mock-script-cart",
            "error",
            "TypeError: cannot read 'total' of undefined",
        ),
        line(5, "mock-script-cart", "info", "done"),
    ]
}

/// The polls asked since the last call, answered from `engine`; how many there were.
fn answer_polls(model: &mut Model, engine: &[ScriptLogEntry]) -> usize {
    let mut polls = 0;
    for request in model.take_requests() {
        if let HostRequest::GetScriptLogs(after) = request {
            polls += 1;
            let fresh = engine.iter().filter(|l| l.seq > after).cloned().collect();
            model.update(Msg::Host(HostResult::ScriptLogs(fresh)));
        }
    }
    polls
}

/// Scripting open at `width` x `height` on the mock's script, the console's first poll
/// answered from `engine`, drawn once so the mouse has its map.
fn scripting(width: u16, height: u16, engine: &[ScriptLogEntry]) -> Model {
    let mut model = test::model(width, height);
    ctrl(&mut model, '3');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));
    assert_eq!(
        answer_polls(&mut model, engine),
        1,
        "the console asks at once"
    );
    let _ = shot(&mut model);
    model
}

#[test]
fn scripting_at_80x24() {
    let mut model = scripting(80, 24, &logs());
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn scripting_at_120x40() {
    let mut model = scripting(120, 40, &logs());
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn scripting_at_200x60() {
    let mut model = scripting(200, 60, &logs());
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn the_console_with_lines_at_80x24() {
    let mut model = scripting(80, 24, &logs());
    model.focus = at(ScriptStop::Console);
    insta::assert_snapshot!(shot(&mut model));
}

#[test]
fn the_reference_under_the_editor_at_80x24() {
    let mut model = scripting(80, 24, &[]);
    model.focus = Focus::Screen(ScreenPart::RuleRail);
    let out = shot(&mut model);
    assert!(out.contains("WHAT A SCRIPT CAN CHANGE"), "{out}");
    // The keys scroll it on to the limits.
    for _ in 0..12 {
        key(&mut model, KeyCode::Char('j'));
    }
    let out = shot(&mut model);
    assert!(out.contains("LIMITS"), "{out}");
    insta::assert_snapshot!(out);
    key(&mut model, KeyCode::Char('g'));
    assert!(shot(&mut model).contains("WHAT A SCRIPT CAN CHANGE"));
}

#[test]
fn the_editor_colours_the_javascript() {
    let mut model = scripting(120, 40, &[]);
    let t = theme();
    let code = crate::theme::code::CodeTheme::for_theme(&t);
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal
        .draw(|f| crate::views::frame::draw(f, &mut model, &t))
        .unwrap();
    let buffer = terminal.backend().buffer().clone();
    // The first `async` on screen: the keyword's colour, not the text's.
    let found = (0..40).find_map(|y| {
        let row: String = (0..120)
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect();
        row.find("async function onResponse").map(|x| (x as u16, y))
    });
    let (x, y) = found.expect("the script on screen");
    assert_eq!(buffer[(x, y)].fg, code.style("keyword").fg.unwrap());
    assert_ne!(code.style("keyword").fg, code.text.fg);
}

#[test]
fn typing_edits_the_code_and_ctrl_s_in_the_editor_saves() {
    let mut model = scripting(120, 40, &[]);
    model.focus = at(ScriptStop::Code);
    key(&mut model, KeyCode::Char('x'));
    assert!(
        draft(&model).code.starts_with('x'),
        "{:?}",
        draft(&model).code
    );
    assert!(editor(&model).dirty(&model.app.rules.as_ref().unwrap().scripts));
    assert!(shot(&mut model).contains("unsaved"));
    // Escape stays in the editor (App.tsx: a code editor uses Escape).
    key(&mut model, KeyCode::Esc);
    assert_eq!(model.focus, at(ScriptStop::Code));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));
    // Undo and redo are the editor's.
    ctrl(&mut model, 'z');
    assert!(!draft(&model).code.starts_with('x'));
    ctrl(&mut model, 'y');
    assert!(draft(&model).code.starts_with('x'));
    let _ = model.take_requests();
    ctrl(&mut model, 's');
    let saved = model.take_requests().into_iter().find_map(|r| match r {
        HostRequest::SaveRulesTagged(rules, _) => Some(rules),
        _ => None,
    });
    let saved = saved.expect("Ctrl+S saved");
    assert!(saved.scripts[0].code.starts_with('x'));
    // Tab goes on to Clear.
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, at(ScriptStop::Clear));
}

#[test]
fn ctrl_s_in_the_editor_checks_a_saved_rule_too() {
    let mut model = test::model(120, 40);
    model.app.rules.as_mut().unwrap().scripts[0].run_on_response = false;
    ctrl(&mut model, '3');
    let _ = answer_polls(&mut model, &[]);
    model.focus = at(ScriptStop::Code);
    ctrl(&mut model, 's');
    assert_eq!(
        model.ui.toast.as_ref().map(|t| t.text.as_str()),
        Some("Tick Request, Response or Answer without the server")
    );
    // Elsewhere Ctrl+S saves only edits, so it says nothing.
    model.ui.toast = None;
    model.focus = at(ScriptStop::Clear);
    ctrl(&mut model, 's');
    assert!(model.ui.toast.is_none());
}

#[test]
fn the_ticks_edit_the_draft_and_no_server_runs_the_response() {
    let mut model = scripting(120, 40, &[]);
    assert!(!draft(&model).run_on_request && draft(&model).run_on_response);
    model.focus = at(ScriptStop::Request);
    key(&mut model, KeyCode::Char(' '));
    assert!(draft(&model).run_on_request);
    assert!(shot(&mut model).contains("onRequest · onResponse"));
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, at(ScriptStop::Response));
    key(&mut model, KeyCode::Enter);
    assert!(!draft(&model).run_on_response);
    key(&mut model, KeyCode::Enter);
    assert!(draft(&model).run_on_response);
    key(&mut model, KeyCode::Enter);
    key(&mut model, KeyCode::Tab);
    assert_eq!(model.focus, at(ScriptStop::NoServer));
    key(&mut model, KeyCode::Char(' '));
    let rule = draft(&model).clone();
    assert!(rule.answer_without_server && parts::runs_on_response(&rule));
    let out = shot(&mut model);
    assert!(out.contains(NO_SERVER_NOTE), "{out}");
    // Without the server the response tick cannot be undone.
    model.focus = at(ScriptStop::Response);
    key(&mut model, KeyCode::Char(' '));
    assert!(!draft(&model).run_on_response);
    assert_eq!(parts::functions(draft(&model)), "onRequest · onResponse");
}

#[test]
fn a_click_ticks_and_puts_the_keyboard_in_the_editor() {
    let mut model = scripting(120, 40, &[]);
    let request = model
        .frame
        .hit
        .rect(Target::Rule(RuleHit::Stop(RuleStop::Script(
            ScriptStop::Request,
        ))))
        .expect("drawn");
    send(&mut model, click_at(request.x, request.y));
    assert!(draft(&model).run_on_request);
    let code = model
        .frame
        .hit
        .rect(Target::Rule(RuleHit::Stop(RuleStop::Script(
            ScriptStop::Code,
        ))))
        .expect("drawn");
    send(&mut model, click_at(code.x + 8, code.y + 2));
    assert_eq!(model.focus, at(ScriptStop::Code));
    assert_eq!(editor(&model).script.code.cursor().0, 1);
}

#[test]
fn discard_puts_the_code_back_in_the_editor() {
    let mut model = scripting(120, 40, &[]);
    let before = draft(&model).code.clone();
    model.focus = at(ScriptStop::Code);
    key(&mut model, KeyCode::Char('x'));
    // Through the unsaved bar: Esc out of the editor's field, then the leave asks.
    model.focus = at(ScriptStop::Clear);
    key(&mut model, KeyCode::Esc);
    assert!(model.ui.pending_leave().is_some());
    model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Unsaved(
        crate::model::rules::Choice::Discard,
    )));
    key(&mut model, KeyCode::Enter);
    // Discarding the leave goes back to capture and drops the screen.
    assert_eq!(model.ui.view, View::Capture);
    ctrl(&mut model, '3');
    assert_eq!(draft(&model).code, before);
    assert_eq!(editor(&model).script.code.text(), before);
}

#[test]
fn another_rule_gets_its_own_editor_and_console() {
    let mut model = test::model(120, 40);
    let mut other = reroute_logic::drafts::new_script_rule("another-script".into());
    other.matcher.url = "*://b.test/*".into();
    other.code = "// b\n".into();
    model.app.rules.as_mut().unwrap().scripts.push(other);
    ctrl(&mut model, '3');
    let _ = answer_polls(&mut model, &logs());
    let _ = shot(&mut model);
    assert_eq!(editor(&model).script.console.entries.len(), 4);
    model.focus = at(ScriptStop::Code);
    key(&mut model, KeyCode::End);
    assert_ne!(editor(&model).script.code.cursor(), (0, 0));

    model.focus = Focus::Screen(ScreenPart::RuleList);
    key(&mut model, KeyCode::Down);
    assert_eq!(draft(&model).id, "another-script");
    assert_eq!(editor(&model).script.code.text(), "// b\n");
    assert_eq!(editor(&model).script.code.cursor(), (0, 0));
    assert!(editor(&model).script.console.entries.is_empty());
    // Its console asks from the start and keeps its own lines.
    assert_eq!(answer_polls(&mut model, &logs()), 1);
    let console = &editor(&model).script.console;
    assert_eq!(console.entries.len(), 1);
    assert_eq!(console.entries[0].message, "not this script's");
}

#[test]
fn clear_empties_the_engines_console_and_this_one() {
    let mut model = scripting(120, 40, &logs());
    assert!(shot(&mut model).contains("flags missing"));
    model.focus = at(ScriptStop::Clear);
    key(&mut model, KeyCode::Enter);
    assert!(model
        .take_requests()
        .iter()
        .any(|r| matches!(r, HostRequest::ClearScriptLogs)));
    let out = shot(&mut model);
    assert!(out.contains("Nothing logged yet"), "{out}");
    assert!(editor(&model).script.console.entries.is_empty());
    // Lines already seen are not asked for again.
    assert_eq!(editor(&model).script.console.last_seq, 5);
    // Clear stays where it was, disabled.
    assert_eq!(model.focus, at(ScriptStop::Clear));
    key(&mut model, KeyCode::Enter);
    assert!(model.take_requests().is_empty());
}

#[test]
fn the_console_scrolls_and_follows_at_the_end() {
    let engine: Vec<_> = (1..=30)
        .map(|seq| line(seq, "mock-script-cart", "log", &format!("line {seq}")))
        .collect();
    let mut model = scripting(120, 40, &engine[..20]);
    assert_eq!(editor(&model).script.console.offset, 10);
    model.focus = at(ScriptStop::Console);
    key(&mut model, KeyCode::Char('k'));
    key(&mut model, KeyCode::Up);
    assert_eq!(editor(&model).script.console.offset, 8);
    for _ in 0..console::POLL_TICKS {
        model.update(Msg::Tick);
    }
    assert_eq!(answer_polls(&mut model, &engine), 1);
    assert_eq!(
        editor(&model).script.console.offset,
        8,
        "scrolled up the view stays"
    );
    key(&mut model, KeyCode::Char('G'));
    assert_eq!(editor(&model).script.console.offset, 20);
    assert!(shot(&mut model).contains("line 30"));
}

#[test]
fn the_console_polls_on_the_tick_only_while_the_screen_is_shown() {
    let mut model = test::model(120, 40);
    for _ in 0..20 {
        model.update(Msg::Tick);
    }
    assert_eq!(answer_polls(&mut model, &logs()), 0, "not on capture");

    ctrl(&mut model, '3');
    assert_eq!(answer_polls(&mut model, &logs()), 1, "at once on opening");
    for _ in 0..console::POLL_TICKS - 1 {
        model.update(Msg::Tick);
    }
    assert_eq!(answer_polls(&mut model, &logs()), 0, "not before 700 ms");
    model.update(Msg::Tick);
    assert_eq!(answer_polls(&mut model, &logs()), 1, "then every 700 ms");
    // One poll at a time: an unanswered one holds the next.
    for _ in 0..console::POLL_TICKS {
        model.update(Msg::Tick);
    }
    let held = model.take_requests();
    assert_eq!(held.len(), 1);
    for _ in 0..console::POLL_TICKS * 2 {
        model.update(Msg::Tick);
    }
    assert_eq!(answer_polls(&mut model, &[]), 0);

    // Off the screen nothing is asked.
    ctrl(&mut model, '0');
    assert_eq!(model.ui.view, View::Capture);
    model.update(Msg::Host(HostResult::ScriptLogs(Vec::new())));
    for _ in 0..console::POLL_TICKS * 3 {
        model.update(Msg::Tick);
    }
    assert_eq!(answer_polls(&mut model, &logs()), 0, "not after leaving");
}

#[test]
fn the_list_says_when_it_runs_and_the_status_counts_the_scripts() {
    let mut model = scripting(120, 40, &[]);
    let out = shot(&mut model);
    assert!(out.contains("cart-flags · response"), "{out}");
    assert!(out.contains("1 script on"), "{out}");
}

// ------------------------------------------------------------------------ completion

fn typed(model: &mut Model, text: &str) {
    for ch in text.chars() {
        key(model, KeyCode::Char(ch));
    }
}

fn code(model: &Model) -> &Editor {
    &editor(model).script.code
}

/// Scripting with the keyboard in the editor, on the empty line at the end of the code.
fn completing(width: u16, height: u16) -> Model {
    let mut model = scripting(width, height, &[]);
    model.focus = at(ScriptStop::Code);
    send(&mut model, press_with(KeyCode::End, KeyModifiers::CONTROL));
    assert_eq!(code(&model).cursor(), (4, 0));
    model
}

/// `reroute.store.` typed: the store's methods are offered, and the status bar says what
/// the list's keys do.
fn store_methods_at(width: u16, height: u16) -> String {
    let mut model = completing(width, height);
    typed(&mut model, "reroute.store.");
    assert!(code(&model).completion_open());
    let out = shot(&mut model);
    for method in [
        "get",
        "set",
        "update",
        "increment",
        "delete",
        "keys",
        "clear",
    ] {
        assert!(out.contains(&format!(" {method} ")), "{method}: {out}");
    }
    assert!(out.contains(COMPLETION_HINT), "{out}");
    assert!(!out.contains("Ctrl+N new"), "{out}");
    out
}

#[test]
fn completion_of_the_store_at_80x24() {
    insta::assert_snapshot!(store_methods_at(80, 24));
}

#[test]
fn completion_of_the_store_at_120x40() {
    insta::assert_snapshot!(store_methods_at(120, 40));
}

#[test]
fn completion_of_the_store_at_200x60() {
    insta::assert_snapshot!(store_methods_at(200, 60));
}

#[test]
fn tab_takes_the_item_into_the_draft_with_the_cursor_in_its_quotes() {
    let mut model = completing(120, 40);
    typed(&mut model, "reroute.store.");
    assert_eq!(code(&model).completion_choice(), Some("get"));
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Down);
    assert_eq!(code(&model).completion_choice(), Some("increment"));
    key(&mut model, KeyCode::Tab);
    assert!(!code(&model).completion_open());
    assert_eq!(
        model.focus,
        at(ScriptStop::Code),
        "Tab took the item, not the focus"
    );
    assert!(
        draft(&model)
            .code
            .ends_with("}\nreroute.store.increment(\"\")"),
        "{:?}",
        draft(&model).code
    );
    assert_eq!(code(&model).cursor(), (4, 25));
    // The key goes in between the quotes.
    typed(&mut model, "hits");
    assert!(draft(&model)
        .code
        .ends_with("reroute.store.increment(\"hits\")"));
    // The status bar has the view's keys again.
    let out = shot(&mut model);
    assert!(
        !out.contains(COMPLETION_HINT) && out.contains("Ctrl+N new"),
        "{out}"
    );
}

#[test]
fn enter_takes_a_handler_with_the_cursor_on_its_empty_line() {
    let mut model = completing(120, 40);
    typed(&mut model, "onReq");
    assert_eq!(code(&model).completion_choice(), Some("onRequest"));
    key(&mut model, KeyCode::Enter);
    assert!(draft(&model).code.ends_with(
        "}\nasync function onRequest(context, url, request) {\n  \n  return request;\n}"
    ));
    assert_eq!(code(&model).cursor(), (5, 2));
}

#[test]
fn esc_closes_the_list_and_leaves_the_text_and_the_screen() {
    let mut model = completing(120, 40);
    typed(&mut model, "console.");
    let before = draft(&model).code.clone();
    assert!(code(&model).completion_open());
    key(&mut model, KeyCode::Esc);
    assert!(!code(&model).completion_open());
    assert_eq!(draft(&model).code, before);
    assert_eq!(model.focus, at(ScriptStop::Code));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));
    assert!(model.ui.pending_leave().is_none());
    // Enter is a newline again.
    key(&mut model, KeyCode::Enter);
    assert_eq!(code(&model).cursor(), (5, 0));
}

#[test]
fn up_down_ctrl_n_and_ctrl_p_move_round_the_list() {
    let mut model = completing(120, 40);
    typed(&mut model, "reroute.store.");
    let rules_before = model.app.rules.as_ref().unwrap().scripts.len();
    key(&mut model, KeyCode::Up);
    assert_eq!(
        code(&model).completion_choice(),
        Some("clear"),
        "round the top"
    );
    key(&mut model, KeyCode::Down);
    assert_eq!(
        code(&model).completion_choice(),
        Some("get"),
        "round the end"
    );
    ctrl(&mut model, 'n');
    assert_eq!(code(&model).completion_choice(), Some("set"));
    ctrl(&mut model, 'p');
    assert_eq!(code(&model).completion_choice(), Some("get"));
    // Ctrl+N was the list's, not New.
    assert_eq!(draft(&model).id, "mock-script-cart");
    assert_eq!(
        model.app.rules.as_ref().unwrap().scripts.len(),
        rules_before
    );
    assert_eq!(code(&model).cursor(), (4, 14), "the cursor stayed");
}

#[test]
fn ctrl_space_opens_the_list_on_demand() {
    let mut model = completing(120, 40);
    assert!(!code(&model).completion_open());
    send(
        &mut model,
        press_with(KeyCode::Char(' '), KeyModifiers::CONTROL),
    );
    assert!(code(&model).completion_open());
    assert_eq!(code(&model).completion_choice(), Some("reroute"));
    assert!(draft(&model).code.ends_with("}\n"), "nothing typed");
    // Typing narrows it.
    typed(&mut model, "con");
    assert_eq!(code(&model).completion_choice(), Some("context"));
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Tab);
    assert!(draft(&model).code.ends_with("}\nconsole"));
}

#[test]
fn a_dot_after_an_unknown_owner_offers_nothing() {
    let mut model = completing(120, 40);
    typed(&mut model, "other.");
    assert!(!code(&model).completion_open());
    let out = shot(&mut model);
    assert!(!out.contains(COMPLETION_HINT), "{out}");
    // Nor inside a string, nor on demand there.
    typed(&mut model, " \"reroute.");
    assert!(!code(&model).completion_open());
    send(
        &mut model,
        press_with(KeyCode::Char(' '), KeyModifiers::CONTROL),
    );
    assert!(!code(&model).completion_open());
}

#[test]
fn leaving_the_editor_closes_the_list() {
    let mut model = completing(120, 40);
    typed(&mut model, "reroute.");
    assert!(code(&model).completion_open());
    model.focus = at(ScriptStop::Clear);
    let _ = shot(&mut model);
    assert!(!code(&model).completion_open());
}
