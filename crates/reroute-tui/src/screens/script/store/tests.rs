//! The Store panel driven as the terminal drives it: `Msg::Term` events through
//! `event_loop::step`, and what the model asks of the host answered by a fake host over
//! the engine's own `KvStore`, the way `host.rs` answers (ARCHITECTURE.md D10).

use super::*;
use crate::event_loop::step;
use crate::model::rules::RuleStop;
use crate::msg::Msg;
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render, theme};
use reroute_core::{KvEntry, KvSnapshot, KvStore};
use reroute_logic::command::parse_command;
use serde_json::json;
use std::time::Duration;

/// A clock far enough ahead that the fixture's deadlines are still to come whenever the
/// tests run, so the store keeps them; the relative times count from it.
const NOW: u64 = 4_000_000_000_000;
const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// `host.rs` for the store: the same `Core` calls on a `KvStore`, the change signal as
/// `KvChanged` after every change.
struct FakeHost {
    kv: KvStore,
    /// The clock `KvEntries` carries; None for the real one.
    now: Option<u64>,
}

impl FakeHost {
    fn new(entries: Vec<KvEntry>) -> Self {
        let kv = KvStore::new();
        kv.restore(KvSnapshot { entries });
        FakeHost { kv, now: Some(NOW) }
    }

    fn answer(&self, request: HostRequest) -> Vec<HostResult> {
        let before = *self.kv.subscribe().borrow();
        let mut answers = match request {
            HostRequest::KvList => vec![HostResult::KvEntries {
                entries: self.kv.entries(""),
                now: self.now.unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_millis() as u64
                }),
            }],
            HostRequest::KvSet { key, value } => {
                let result = self.kv.set(&key, value, None).map_err(|e| e.to_string());
                vec![HostResult::KvSaved { key, result }]
            }
            HostRequest::KvDelete(key) => {
                let _ = self.kv.delete(&key);
                vec![]
            }
            HostRequest::KvClear => {
                let count = self.kv.len();
                self.kv.clear();
                vec![HostResult::KvCleared(count)]
            }
            // The console's polls: nothing logged.
            HostRequest::GetScriptLogs(_) => vec![HostResult::ScriptLogs(vec![])],
            _ => vec![],
        };
        if *self.kv.subscribe().borrow() != before {
            answers.push(HostResult::KvChanged);
        }
        answers
    }
}

/// Applies a message through the loop's `step`, then answers what it asked for, and what
/// the answers ask for in turn, until nothing is asked. The requests seen, in order.
fn run(model: &mut Model, host: &FakeHost, msg: Msg) -> Vec<HostRequest> {
    let mut seen = Vec::new();
    let mut pending = step(model, msg).requests;
    while !pending.is_empty() {
        let mut next = Vec::new();
        for request in pending {
            seen.push(request.clone());
            for answer in host.answer(request) {
                next.extend(step(model, Msg::Host(answer)).requests);
            }
        }
        pending = next;
    }
    seen
}

fn shot(model: &mut Model) -> String {
    let (w, h) = model.size;
    let t = theme();
    render(w, h, |f| crate::views::frame::draw(f, model, &t))
}

fn send(model: &mut Model, host: &FakeHost, event: Event) -> Vec<HostRequest> {
    run(model, host, Msg::Term(event))
}

fn key(model: &mut Model, host: &FakeHost, code: KeyCode) -> Vec<HostRequest> {
    send(model, host, press(code))
}

fn ctrl(model: &mut Model, host: &FakeHost, c: char) -> Vec<HostRequest> {
    send(
        model,
        host,
        press_with(KeyCode::Char(c), KeyModifiers::CONTROL),
    )
}

fn typed(model: &mut Model, host: &FakeHost, text: &str) {
    for c in text.chars() {
        let _ = key(model, host, KeyCode::Char(c));
    }
}

fn entry(key: &str, value: serde_json::Value, ago: u64, expires: Option<u64>) -> KvEntry {
    KvEntry {
        key: key.into(),
        value,
        updated: NOW - ago,
        expires: expires.map(|after| NOW + after),
    }
}

/// What scripts left: a token with a deadline, counters, an object, flags.
fn fixture() -> Vec<KvEntry> {
    vec![
        entry(
            "session:token",
            json!("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiI0MiJ9.c2lnbmF0dXJl"),
            2 * MINUTE,
            Some(55 * MINUTE),
        ),
        entry("hits", json!(42), 10_000, None),
        entry("shared.count", json!(7), 3 * HOUR, None),
        entry(
            "user:42",
            json!({"name": "Ada Lovelace", "roles": ["admin", "dev"], "prefs": {"theme": "dark", "lang": "en"}}),
            2 * DAY,
            None,
        ),
        entry(
            "feature-flags",
            json!({"newCheckout": true, "betaSearch": false}),
            45 * MINUTE,
            Some(2 * DAY),
        ),
    ]
}

/// The mock's model at a size, with `store` run from the command bar and the list in.
fn opened(width: u16, height: u16, host: &FakeHost) -> Model {
    let mut model = test::model(width, height);
    let _ = shot(&mut model);
    let _ = ctrl(&mut model, host, 'k');
    typed(&mut model, host, "store");
    let asked = key(&mut model, host, KeyCode::Enter);
    assert!(!model.ui.command_open);
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));
    assert!(model.store.open);
    assert_eq!(model.focus, FOCUS);
    assert!(
        model.store.entries.is_some(),
        "the list is asked for and answered: {asked:?}"
    );
    let _ = shot(&mut model);
    model
}

fn toast(model: &Model) -> Option<String> {
    model.ui.toast.as_ref().map(|t| t.text.clone())
}

fn status_line(model: &mut Model) -> String {
    let out = shot(model);
    out.lines().last().unwrap_or_default().to_string()
}

fn keys(model: &Model) -> Vec<String> {
    model
        .store
        .entries()
        .iter()
        .map(|e| e.key.clone())
        .collect()
}

// --------------------------------------------------------------------------- snapshots

#[test]
fn the_panel_with_entries_at_the_three_sizes() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let host = FakeHost::new(fixture());
        let mut model = opened(w, h, &host);
        insta::assert_snapshot!(format!("store_{w}x{h}"), shot(&mut model));
    }
}

#[test]
fn the_panel_empty_at_the_three_sizes() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let host = FakeHost::new(vec![]);
        let mut model = opened(w, h, &host);
        let out = shot(&mut model);
        assert!(out.contains("Nothing stored yet."), "{w}x{h}:\n{out}");
        insta::assert_snapshot!(format!("store_empty_{w}x{h}"), out);
    }
}

#[test]
fn the_editor_at_120x40() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    // `user:42`, the fourth key in order.
    let _ = key(&mut model, &host, KeyCode::Char('G'));
    let _ = key(&mut model, &host, KeyCode::Enter);
    insta::assert_snapshot!("store_edit_120x40", shot(&mut model));
}

// ------------------------------------------------------------------------------- keys

#[test]
fn the_status_bar_counts_the_keys_and_shows_the_panels_keys() {
    let host = FakeHost::new(fixture());
    let mut model = opened(200, 60, &host);
    let status = status_line(&mut model);
    assert!(status.contains("5 keys"), "{status}");
    for hint in [
        "Ctrl+K command",
        "Enter edit",
        "d delete",
        "C clear all",
        "esc close",
    ] {
        assert!(status.contains(hint), "{hint}: {status}");
    }
    // In the editor: save and cancel.
    let _ = key(&mut model, &host, KeyCode::Enter);
    let status = status_line(&mut model);
    assert!(
        status.contains("Ctrl+S save") && status.contains("esc cancel"),
        "{status}"
    );
    // Away from the panel the screen's own keys come back, the count stays.
    let _ = key(&mut model, &host, KeyCode::Esc);
    model.focus = Focus::Screen(ScreenPart::RuleList);
    let status = status_line(&mut model);
    assert!(
        status.contains("5 keys") && status.contains("Ctrl+N new"),
        "{status}"
    );
}

#[test]
fn the_keys_move_through_the_list() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    assert_eq!(
        keys(&model),
        [
            "feature-flags",
            "hits",
            "session:token",
            "shared.count",
            "user:42"
        ]
    );
    assert_eq!(model.store.cursor, 0);
    let _ = key(&mut model, &host, KeyCode::Char('j'));
    let _ = key(&mut model, &host, KeyCode::Down);
    assert_eq!(model.store.current().unwrap().key, "session:token");
    let _ = key(&mut model, &host, KeyCode::Char('k'));
    assert_eq!(model.store.cursor, 1);
    let _ = key(&mut model, &host, KeyCode::Char('G'));
    assert_eq!(model.store.cursor, 4);
    let _ = key(&mut model, &host, KeyCode::Down);
    assert_eq!(model.store.cursor, 4, "the last row stays");
    let _ = key(&mut model, &host, KeyCode::Char('g'));
    assert_eq!(model.store.cursor, 0);
    let _ = ctrl(&mut model, &host, 'd');
    assert_eq!(model.store.cursor, 4);
    let _ = ctrl(&mut model, &host, 'u');
    assert_eq!(model.store.cursor, 0);
    let out = shot(&mut model);
    assert!(out.contains("▸ feature-flags"), "{out}");
}

#[test]
fn enter_edits_the_value_and_ctrl_s_saves_it_when_it_is_json() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    let _ = key(&mut model, &host, KeyCode::Char('j'));
    let _ = key(&mut model, &host, KeyCode::Enter);
    let edit = model.store.edit.as_ref().expect("the editor");
    assert_eq!(edit.key, "hits");
    assert_eq!(edit.editor.text(), "42");
    assert!(crate::views::tab_order::typing(&model));

    // Not JSON: the status line says why, nothing is sent.
    let _ = key(&mut model, &host, KeyCode::End);
    typed(&mut model, &host, " oops");
    let asked = ctrl(&mut model, &host, 's');
    assert!(asked.is_empty(), "{asked:?}");
    let error = model.store.edit.as_ref().unwrap().error.clone().unwrap();
    assert!(error.starts_with("Not JSON: "), "{error}");
    assert!(shot(&mut model).contains("Not JSON: "));

    // JSON: sent, saved, the editor closes on the key, the list follows the store.
    for _ in 0..5 {
        let _ = key(&mut model, &host, KeyCode::Backspace);
    }
    typed(&mut model, &host, "0");
    let asked = ctrl(&mut model, &host, 's');
    assert!(
        matches!(&asked[0], HostRequest::KvSet { key, value } if key == "hits" && *value == json!(420)),
        "{asked:?}"
    );
    assert!(
        asked.iter().any(|r| matches!(r, HostRequest::KvList)),
        "the change brings the list again: {asked:?}"
    );
    assert!(model.store.edit.is_none());
    assert_eq!(host.kv.get("hits"), Some(json!(420)));
    assert_eq!(model.store.current().unwrap().key, "hits");
    assert_eq!(model.store.current().unwrap().value, json!(420));
    assert_eq!(model.focus, FOCUS);
}

#[test]
fn a_value_the_store_refuses_says_why_in_the_editor() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    let _ = key(&mut model, &host, KeyCode::Enter);
    // More than the 256 KB a value may take.
    let big = format!("\"{}\"", "x".repeat(300 * 1024));
    if let Some(edit) = model.store.edit.as_mut() {
        edit.editor.set_text(&big);
    }
    let asked = ctrl(&mut model, &host, 's');
    assert!(
        matches!(&asked[..], [HostRequest::KvSet { .. }]),
        "{asked:?}"
    );
    let edit = model.store.edit.as_ref().expect("still editing");
    let error = edit.error.as_deref().unwrap();
    assert!(error.contains("256 KB"), "{error}");
    assert!(!edit.saving);
    assert!(shot(&mut model).contains("the store keeps at most 256 KB"));
}

#[test]
fn delete_and_d_delete_the_key_at_once() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    let _ = key(&mut model, &host, KeyCode::Char('j'));
    let asked = key(&mut model, &host, KeyCode::Char('d'));
    assert!(
        matches!(&asked[0], HostRequest::KvDelete(key) if key == "hits"),
        "{asked:?}"
    );
    assert_eq!(host.kv.get("hits"), None);
    assert_eq!(
        keys(&model),
        ["feature-flags", "session:token", "shared.count", "user:42"]
    );
    // The cursor stays on the row, now the next key.
    assert_eq!(model.store.current().unwrap().key, "session:token");
    let _ = key(&mut model, &host, KeyCode::Delete);
    assert_eq!(
        host.kv.keys(""),
        ["feature-flags", "shared.count", "user:42"]
    );
    assert!(status_line(&mut model).contains("3 keys"));
}

#[test]
fn shift_c_clears_every_key_at_once_and_a_toast_counts_them() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    // No question, as in the window: the keys go on the key press.
    let asked = key(&mut model, &host, KeyCode::Char('C'));
    assert!(matches!(asked[0], HostRequest::KvClear), "{asked:?}");
    assert!(host.kv.is_empty());
    assert!(model.store.is_empty() && model.store.open);
    assert_eq!(model.focus, FOCUS);
    assert_eq!(
        toast(&model).as_deref(),
        Some("Cleared 5 keys from the store")
    );
    let out = shot(&mut model);
    assert!(out.contains("Nothing stored yet."), "{out}");
    // Nothing left: the toast says so, as the window's does.
    let asked = send(
        &mut model,
        &host,
        press_with(KeyCode::Char('C'), KeyModifiers::SHIFT),
    );
    assert!(matches!(asked[0], HostRequest::KvClear), "{asked:?}");
    assert_eq!(toast(&model).as_deref(), Some("The store is already empty"));
}

#[test]
fn esc_goes_back_one_step_at_a_time() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    let _ = key(&mut model, &host, KeyCode::Enter);
    assert!(model.store.edit.is_some());
    // Out of the editor, edits dropped.
    typed(&mut model, &host, "1");
    let _ = key(&mut model, &host, KeyCode::Esc);
    assert!(model.store.edit.is_none() && model.store.open);
    assert_eq!(model.focus, FOCUS);
    assert_eq!(
        host.kv.get("feature-flags").unwrap()["newCheckout"],
        json!(true)
    );
    // The panel closes; the keyboard goes back to the rules.
    let _ = key(&mut model, &host, KeyCode::Esc);
    assert!(!model.store.open);
    assert_eq!(model.focus, Focus::Screen(ScreenPart::RuleList));
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));
    assert!(!status_line(&mut model).contains("keys"));
    // Then the screen.
    let _ = key(&mut model, &host, KeyCode::Esc);
    assert_eq!(model.ui.view, View::Capture);
}

#[test]
fn tab_walks_into_the_panel_after_the_screen() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    let stops = crate::views::tab_order::stops(&model);
    let at = stops.iter().position(|s| *s == FOCUS).expect("a stop");
    assert!(matches!(stops[at + 1], Focus::StatusBar(_)), "{stops:?}");
    assert!(matches!(
        stops[at - 1],
        Focus::Screen(ScreenPart::Rule(_) | ScreenPart::RuleRail)
    ));
    let _ = send(
        &mut model,
        &host,
        press_with(KeyCode::BackTab, KeyModifiers::SHIFT),
    );
    assert_ne!(model.focus, FOCUS);
    let _ = key(&mut model, &host, KeyCode::Tab);
    assert_eq!(model.focus, FOCUS);
    // The screen keeps its stops with the panel open.
    assert!(stops.contains(&Focus::Screen(ScreenPart::Rule(RuleStop::New))));
}

#[test]
fn store_key_opens_at_the_key_and_store_clear_clears() {
    let host = FakeHost::new(fixture());
    let mut model = test::model(120, 40);
    let _ = shot(&mut model);
    let command = parse_command("store shared.count").command.unwrap();
    crate::commands::run_command(&mut model, command, None);
    let _ = run(&mut model, &host, Msg::Tick);
    assert!(model.store.open);
    assert_eq!(model.store.current().unwrap().key, "shared.count");
    let out = shot(&mut model);
    assert!(out.contains("▸ shared.count"), "{out}");

    let command = parse_command("store clear").command.unwrap();
    crate::commands::run_command(&mut model, command, None);
    let asked = run(&mut model, &host, Msg::Tick);
    assert!(host.kv.is_empty(), "{asked:?}");
    assert!(model.store.is_empty() && model.store.open);
    assert_eq!(
        toast(&model).as_deref(),
        Some("Cleared 5 keys from the store")
    );
}

#[test]
fn the_command_bar_suggests_the_stores_keys() {
    let host = FakeHost::new(fixture());
    let mut model = test::model(120, 40);
    let _ = shot(&mut model);
    let asked = ctrl(&mut model, &host, 'k');
    assert!(
        asked.iter().any(|r| matches!(r, HostRequest::KvList)),
        "{asked:?}"
    );
    typed(&mut model, &host, "st");
    let out = shot(&mut model);
    assert!(
        out.contains("store [key | clear]") && out.contains("5 keys"),
        "{out}"
    );
    typed(&mut model, &host, "ore se");
    let out = shot(&mut model);
    assert!(out.contains("FROM THE STORE"), "{out}");
    assert!(out.contains("session:token"), "{out}");
    insta::assert_snapshot!("store_key_suggestions_120x40", out);
    // Down to the key, Enter: opens at it.
    let _ = key(&mut model, &host, KeyCode::Down);
    let _ = key(&mut model, &host, KeyCode::Up);
    let _ = key(&mut model, &host, KeyCode::Enter);
    assert!(!model.ui.command_open);
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Script));
    assert_eq!(model.store.current().unwrap().key, "session:token");
}

#[test]
fn the_list_follows_the_stores_change_signal_while_it_shows() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    // A script writes: the signal brings the list again.
    host.kv
        .set("zz:new", json!("fresh"), Some(Duration::from_secs(60)))
        .unwrap();
    let asked = run(&mut model, &host, Msg::Host(HostResult::KvChanged));
    assert!(matches!(asked[..], [HostRequest::KvList]), "{asked:?}");
    assert_eq!(model.store.len(), 6);
    // Closed, the signal is only remembered; the list is asked for when it opens.
    let _ = key(&mut model, &host, KeyCode::Esc);
    host.kv.delete("zz:new");
    let asked = run(&mut model, &host, Msg::Host(HostResult::KvChanged));
    assert!(asked.is_empty(), "{asked:?}");
    crate::screens::script::store::open(&mut model, None);
    let asked = run(&mut model, &host, Msg::Tick);
    assert!(
        asked.iter().any(|r| matches!(r, HostRequest::KvList)),
        "{asked:?}"
    );
    assert_eq!(model.store.len(), 5);
}

#[test]
fn the_mouse_selects_a_row_and_clear_all_clears() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    model.focus = Focus::Screen(ScreenPart::RuleList);
    let row = model
        .frame
        .hit
        .rect(Target::Store(StoreHit::Row(2)))
        .expect("the third row on screen");
    let _ = send(&mut model, &host, click_at(row.x + 3, row.y));
    assert_eq!(model.focus, FOCUS);
    assert_eq!(model.store.current().unwrap().key, "session:token");
    let _ = shot(&mut model);
    let clear = model
        .frame
        .hit
        .rect(Target::Store(StoreHit::Clear))
        .unwrap();
    let _ = send(&mut model, &host, click_at(clear.x, clear.y));
    assert!(host.kv.is_empty());
    assert!(model.store.is_empty());
    assert_eq!(
        toast(&model).as_deref(),
        Some("Cleared 5 keys from the store")
    );
}

#[test]
fn a_paste_goes_into_the_editor() {
    let host = FakeHost::new(fixture());
    let mut model = opened(120, 40, &host);
    let _ = key(&mut model, &host, KeyCode::Char('j'));
    let _ = key(&mut model, &host, KeyCode::Enter);
    let _ = ctrl(&mut model, &host, 'a');
    let _ = send(&mut model, &host, Event::Paste("[1, 2]".into()));
    assert_eq!(model.store.edit.as_ref().unwrap().editor.text(), "[1, 2]");
    let _ = ctrl(&mut model, &host, 's');
    assert_eq!(host.kv.get("hits"), Some(json!([1, 2])));
}
