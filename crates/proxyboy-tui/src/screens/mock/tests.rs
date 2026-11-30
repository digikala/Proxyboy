//! The Mocks panel driven as the terminal drives it (`Msg::Term` into the model, host
//! answers back, the frame drawn into a `TestBackend`), after the app's
//! `screens/mock/tests.rs`: the file's text beside the draft, what is unsaved, the file
//! written before the rule is saved, the picker, the delay, a paste into the editor.

use std::path::PathBuf;

use crossterm::event::{Event, KeyCode, KeyModifiers};
use proxyboy_core::rules::{MockRule, MockTarget};
use proxyboy_logic::mock_text::NEW_FILE_TEMPLATE;

use super::*;
use crate::model::rules::RuleEditor;
use crate::model::ui::{RuleToolView, View};
use crate::msg::Msg;
use crate::views::test;
use crate::widgets::test::{click_at, press, press_with, render, theme};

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

fn typed(model: &mut Model, text: &str) {
    for c in text.chars() {
        key(model, KeyCode::Char(c));
    }
}

fn focus(model: &mut Model, s: MockStop) {
    model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Mock(s)));
}

fn editor(model: &Model) -> &RuleEditor<MockRule> {
    match &model.rules.shown {
        Some(Shown::Mock(e)) => e,
        other => panic!("not Mocks: {other:?}"),
    }
}

fn panel(model: &Model) -> &MockPanel {
    &editor(model).mock
}

fn draft(model: &Model) -> MockRule {
    editor(model).draft.clone().expect("a draft")
}

fn saved(model: &Model) -> Vec<MockRule> {
    model.app.rules.as_ref().unwrap().mocks.clone()
}

fn is_dirty(model: &Model) -> bool {
    editor(model).dirty(&saved(model))
}

fn toast(model: &Model) -> Option<String> {
    model.ui.toast.as_ref().map(|t| t.text.clone())
}

fn managed(path: &str) -> MockTarget {
    MockTarget::File {
        path: path.into(),
        managed: true,
    }
}

fn mock(id: &str, url: &str, target: MockTarget) -> MockRule {
    let mut rule = proxyboy_logic::drafts::new_mock_rule(id.into());
    rule.matcher.url = url.into();
    rule.target = target;
    rule
}

/// Mocks open on `rules`, the files read answered from `files`, drawn once so the mouse
/// has its map.
fn mocks(width: u16, height: u16, rules: Vec<MockRule>, files: &[(&str, &str)]) -> Model {
    let mut model = test::model(width, height);
    model.app.rules.as_mut().unwrap().mocks = rules;
    ctrl(&mut model, '1');
    assert_eq!(model.ui.view, View::Rule(RuleToolView::Mock));
    read_files(&mut model, files);
    let _ = shot(&mut model);
    model
}

/// Answers the file reads asked for from `files`; a path not there is not found.
fn read_files(model: &mut Model, files: &[(&str, &str)]) {
    for request in model.take_requests() {
        if let HostRequest::ReadTextFile(path) = request {
            let result = files
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, text)| text.to_string())
                .ok_or_else(|| format!("No such file: {path}"));
            model.update(Msg::Host(HostResult::TextFile { path, result }));
        }
    }
}

/// The file write a save parked on, with its tag.
fn write_asked(model: &mut Model) -> Option<(String, String, String, u64)> {
    let mut found = None;
    for request in model.take_requests() {
        if let HostRequest::WriteMockFileTagged(id, content, extension, tag) = request {
            found = Some((id, content, extension, tag));
        }
    }
    found
}

/// The host writes the file as `/mocks/<id>.<extension>`, then the save it lets go on
/// is answered.
fn write_and_save(model: &mut Model, asked: (String, String, String, u64)) -> String {
    let (id, _, extension, tag) = asked;
    let path = format!("/mocks/{id}.{extension}");
    model.update(Msg::Host(HostResult::MockFileWrittenTagged(
        tag,
        Ok(path.clone()),
    )));
    let saves: Vec<u64> = model
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            HostRequest::SaveRulesTagged(_, tag) => Some(tag),
            _ => None,
        })
        .collect();
    assert_eq!(saves.len(), 1, "one save once the file is written");
    model.update(Msg::Host(HostResult::RulesSavedTagged(
        saves[0],
        Ok(test::status(1)),
    )));
    path
}

fn a_mock() -> Vec<MockRule> {
    vec![mock("a", "api.test/*", managed("/mocks/a.json"))]
}

/// A folder of `/tmp` for the picker, the same on every machine so its name can be in a
/// snapshot.
fn tree(name: &str) -> PathBuf {
    let root = PathBuf::from(format!("/tmp/proxyboy-wp12-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("flags")).unwrap();
    std::fs::write(root.join("answer.json"), "[1, 2]").unwrap();
    std::fs::write(
        root.join("checkout-503.http"),
        "HTTP/1.1 503 Service Unavailable\n\n",
    )
    .unwrap();
    root
}

// ------------------------------------------------------------------------- the logic

#[test]
fn the_delay_keeps_digits_only() {
    assert_eq!(delay_of("2000"), 2000);
    assert_eq!(delay_of("12a3"), 123);
    assert_eq!(delay_of(""), 0);
    assert_eq!(delay_of("ms"), 0);
    assert_eq!(delay_of("1234567890123"), 123_456_789);
}

#[test]
fn the_folder_note_wraps_with_its_examples_in_place() {
    let lines = folder_note(40);
    let text: Vec<String> = lines
        .iter()
        .map(|line| line.iter().map(|(t, _)| t.as_str()).collect())
        .collect();
    assert!(
        text.iter().all(|l| crate::widgets::width(l) <= 40),
        "{text:?}"
    );
    let joined = text.join(" ");
    assert!(joined.contains("with js/app.js."), "{joined}");
    // The example is in fg, the full stop after it is not.
    let last = lines.last().unwrap();
    assert_eq!(last[last.len() - 2], ("js/app.js".to_string(), true));
    assert_eq!(last[last.len() - 1], (".".to_string(), false));
}

// ----------------------------------------------------------------------------- snapshots

#[test]
fn a_managed_file_in_the_editor_at_the_three_sizes() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = mocks(
            w,
            h,
            a_mock(),
            &[("/mocks/a.json", "{\n  \"banner\": \"Sale\"\n}\n")],
        );
        focus(&mut model, MockStop::Code);
        model.dirty = true;
        insta::assert_snapshot!(format!("managed_{w}x{h}"), shot(&mut model));
    }
}

#[test]
fn a_file_of_your_own_at_the_three_sizes() {
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let own = MockTarget::File {
            path: "/Users/me/answer.json".into(),
            managed: false,
        };
        let mut model = mocks(
            w,
            h,
            vec![mock("a", "api.test/*", own)],
            &[("/Users/me/answer.json", "[1, 2]")],
        );
        focus(&mut model, MockStop::CopyIn);
        insta::assert_snapshot!(format!("own_{w}x{h}"), shot(&mut model));
    }
}

#[test]
fn the_picker_open_at_the_three_sizes() {
    let root = tree("snap");
    for (w, h) in [(80, 24), (120, 40), (200, 60)] {
        let mut model = mocks(w, h, a_mock(), &[("/mocks/a.json", "{}")]);
        focus(&mut model, MockStop::Choose);
        key(&mut model, KeyCode::Enter);
        let picking = model.frame.picker.as_mut().expect("the picker");
        assert!(picking.picker.open_folder(&root));
        insta::assert_snapshot!(format!("picker_{w}x{h}"), shot(&mut model));
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_folder_shows_the_note_and_no_card() {
    let mut model = mocks(
        120,
        40,
        vec![mock(
            "a",
            "cdn.test/*",
            MockTarget::Directory {
                path: "/srv/flags/".into(),
            },
        )],
        &[],
    );
    let out = shot(&mut model);
    assert!(out.contains("Folder"), "{out}");
    assert!(out.contains("/srv/flags/"), "{out}");
    assert!(out.contains("picks the file in"), "{out}");
    assert!(
        !out.contains("Body only") && !out.contains("read-only"),
        "{out}"
    );
}

// ---------------------------------------------------------------------- editing, saving

#[test]
fn a_saved_file_is_read_and_its_edits_are_unsaved() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{\"a\": 1}\n")]);
    assert_eq!(panel(&model).content, "{\"a\": 1}\n");
    assert!(!is_dirty(&model));
    focus(&mut model, MockStop::Code);
    // Ctrl+End to the end, then a space typed and taken back.
    send(&mut model, press_with(KeyCode::End, KeyModifiers::CONTROL));
    key(&mut model, KeyCode::Char(' '));
    assert_eq!(panel(&model).content, "{\"a\": 1}\n ");
    assert!(is_dirty(&model));
    assert!(shot(&mut model).contains("unsaved"));
    key(&mut model, KeyCode::Backspace);
    assert!(!is_dirty(&model));
    // Esc stays in the editor; Tab goes on to Format.
    key(&mut model, KeyCode::Esc);
    assert_eq!(
        model.focus,
        Focus::Screen(ScreenPart::Rule(RuleStop::Mock(MockStop::Code)))
    );
    key(&mut model, KeyCode::Tab);
    assert_eq!(
        model.focus,
        Focus::Screen(ScreenPart::Rule(RuleStop::Mock(MockStop::Format)))
    );
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    let mut model = mocks(
        120,
        40,
        vec![mock("a", "api.test/*", managed("/mocks/gone.json"))],
        &[],
    );
    assert_eq!(
        panel(&model).load_error.as_deref(),
        Some("No such file: /mocks/gone.json")
    );
    assert!(!is_dirty(&model));
    assert!(shot(&mut model).contains("Could not read the file: No such file"));
}

#[test]
fn ctrl_s_in_the_editor_writes_the_file_then_saves() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Code);
    send(&mut model, press_with(KeyCode::End, KeyModifiers::CONTROL));
    typed(&mut model, " ");
    ctrl(&mut model, 's');
    // Parked: the file is written first, nothing is saved yet.
    let asked = write_asked(&mut model).expect("the file written first");
    assert_eq!(asked.0, "a");
    assert_eq!(asked.1, "{} ");
    assert_eq!(asked.2, "json");
    assert!(is_dirty(&model));
    write_and_save(&mut model, asked);
    assert!(!is_dirty(&model));
    assert_eq!(saved(&model)[0].target, managed("/mocks/a.json"));
    assert_eq!(panel(&model).disk.as_deref(), Some("{} "));
    assert!(shot(&mut model).contains("saved"));
    // The editor's own Ctrl+S writes also with nothing unsaved, as the app's does.
    ctrl(&mut model, 's');
    assert!(write_asked(&mut model).is_some());
}

#[test]
fn a_new_mock_starts_from_the_template_and_saves_its_file_first() {
    let mut model = mocks(120, 40, Vec::new(), &[]);
    ctrl(&mut model, 'n');
    assert_eq!(panel(&model).content, NEW_FILE_TEMPLATE);
    assert!(is_dirty(&model));
    model.focus = Focus::Screen(ScreenPart::Rule(RuleStop::Url));
    typed(&mut model, "api.test/*");
    ctrl(&mut model, 's');
    let asked = write_asked(&mut model).expect("the file written first");
    let id = draft(&model).id;
    assert_eq!((asked.0.as_str(), asked.2.as_str()), (id.as_str(), "http"));
    assert_eq!(asked.1, NEW_FILE_TEMPLATE);
    assert!(saved(&model).is_empty(), "nothing saved before the file");
    let path = write_and_save(&mut model, asked);
    assert_eq!(draft(&model).target, managed(&path));
    assert_eq!(saved(&model)[0].target, managed(&path));
    assert!(!is_dirty(&model));
}

#[test]
fn a_failed_write_keeps_the_edits_and_says_why() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Code);
    send(&mut model, Event::Paste("{\"b\": 1}".into()));
    ctrl(&mut model, 's');
    let (_, _, _, tag) = write_asked(&mut model).expect("a write");
    model.update(Msg::Host(HostResult::MockFileWrittenTagged(
        tag,
        Err("the disk is full".into()),
    )));
    assert_eq!(
        toast(&model).as_deref(),
        Some("Could not save the file: the disk is full")
    );
    assert!(model
        .take_requests()
        .iter()
        .all(|r| !matches!(r, HostRequest::SaveRulesTagged(..))));
    assert!(is_dirty(&model));
    assert_eq!(saved(&model)[0].target, managed("/mocks/a.json"));
}

#[test]
fn a_paste_goes_into_the_editor_at_the_cursor() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "[]")]);
    focus(&mut model, MockStop::Code);
    key(&mut model, KeyCode::Right);
    send(&mut model, Event::Paste("1, 2".into()));
    assert_eq!(panel(&model).content, "[1, 2]");
    assert!(is_dirty(&model));
}

#[test]
fn format_pretty_prints_the_json_body_or_says_why_not() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{\"a\":[1,2]}")]);
    focus(&mut model, MockStop::Format);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        panel(&model).content,
        "{\n  \"a\": [\n    1,\n    2\n  ]\n}\n"
    );
    assert!(is_dirty(&model));
    focus(&mut model, MockStop::Code);
    ctrl(&mut model, 'a');
    typed(&mut model, "{\"a\":");
    focus(&mut model, MockStop::Format);
    key(&mut model, KeyCode::Enter);
    assert_eq!(
        toast(&model).as_deref(),
        Some("The body is not valid JSON, so it was left as it is")
    );
    assert_eq!(panel(&model).content, "{\"a\":");
}

#[test]
fn file_holds_adds_and_drops_the_head() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Holds);
    key(&mut model, KeyCode::Right);
    assert_eq!(
        panel(&model).content,
        "HTTP/1.1 200 OK\nContent-Type: application/json\n\n{}"
    );
    key(&mut model, KeyCode::Left);
    assert_eq!(panel(&model).content, "{}");
    assert!(!is_dirty(&model));
}

#[test]
fn a_file_and_back_leaves_nothing_unsaved_and_the_folder_is_typed() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Kind);
    key(&mut model, KeyCode::Right);
    assert_eq!(
        draft(&model).target,
        MockTarget::Directory {
            path: String::new()
        }
    );
    assert!(is_dirty(&model));
    focus(&mut model, MockStop::Location);
    typed(&mut model, "/srv/flags");
    assert_eq!(
        draft(&model).target,
        MockTarget::Directory {
            path: "/srv/flags".into()
        }
    );
    focus(&mut model, MockStop::Kind);
    key(&mut model, KeyCode::Left);
    assert_eq!(draft(&model).target, managed("/mocks/a.json"));
    assert!(!is_dirty(&model));
    assert_eq!(panel(&model).content, "{}");
}

#[test]
fn the_delay_field_takes_digits_and_shows_the_number() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Delay);
    assert_eq!(panel(&model).delay.text(), "0");
    key(&mut model, KeyCode::Backspace);
    typed(&mut model, "25ms");
    assert_eq!(draft(&model).delay_ms, 25);
    assert_eq!(panel(&model).delay.text(), "25");
    assert!(is_dirty(&model));
    // Pasted too.
    send(&mut model, Event::Paste("0".into()));
    assert_eq!(draft(&model).delay_ms, 250);
    // Shown in the list's line once saved.
    ctrl(&mut model, 's');
    let asked = write_asked(&mut model).expect("a write");
    write_and_save(&mut model, asked);
    assert!(shot(&mut model).contains("a.json · 250 ms"));
}

#[test]
fn the_delay_field_takes_a_click() {
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    let at = model
        .frame
        .hit
        .rect(Target::Rule(RuleHit::Stop(RuleStop::Mock(MockStop::Delay))))
        .expect("the delay on screen");
    send(&mut model, click_at(at.x + 1, at.y + 1));
    assert_eq!(
        model.focus,
        Focus::Screen(ScreenPart::Rule(RuleStop::Mock(MockStop::Delay)))
    );
}

// ----------------------------------------------------------------------------- the picker

#[test]
fn the_picker_chooses_a_file_of_your_own_which_can_be_copied_in() {
    let root = tree("choose");
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Choose);
    key(&mut model, KeyCode::Enter);
    let picking = model.frame.picker.as_mut().expect("the picker");
    assert!(picking.picker.open_folder(&root));
    // `../`, `flags/`, `answer.json`: down twice, Enter chooses.
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Down);
    key(&mut model, KeyCode::Enter);
    assert!(model.frame.picker.is_none());
    let path = root.join("answer.json").display().to_string();
    assert_eq!(
        draft(&model).target,
        MockTarget::File {
            path: path.clone(),
            managed: false
        }
    );
    read_files(&mut model, &[(path.as_str(), "[1, 2]")]);
    assert_eq!(panel(&model).content, "[1, 2]");
    assert!(panel(&model).editor.read_only);
    let out = shot(&mut model);
    assert!(
        out.contains("read-only") && out.contains("A file of your own"),
        "{out}"
    );
    // Read-only: typing changes nothing, Ctrl+S in it saves nothing.
    focus(&mut model, MockStop::Code);
    typed(&mut model, "x");
    assert_eq!(panel(&model).content, "[1, 2]");
    // Copied in: an editor-managed copy, saved by writing the file.
    focus(&mut model, MockStop::CopyIn);
    key(&mut model, KeyCode::Enter);
    assert_eq!(draft(&model).target, managed(""));
    assert!(!panel(&model).editor.read_only || shot(&mut model).contains("unsaved"));
    let _ = shot(&mut model);
    assert!(!panel(&model).editor.read_only);
    ctrl(&mut model, 's');
    let asked = write_asked(&mut model).expect("the copy written");
    assert_eq!(asked.1, "[1, 2]");
    let written = write_and_save(&mut model, asked);
    assert_eq!(draft(&model).target, managed(&written));
    assert!(!is_dirty(&model));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_picker_chooses_a_folder_and_esc_cancels() {
    let root = tree("folder");
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    focus(&mut model, MockStop::Kind);
    key(&mut model, KeyCode::Right);
    focus(&mut model, MockStop::Choose);
    key(&mut model, KeyCode::Enter);
    let picking = model.frame.picker.as_mut().expect("the picker");
    assert_eq!(picking.picker.kind, PickKind::Folder);
    assert!(picking.picker.open_folder(&root));
    // Esc leaves everything as it was.
    key(&mut model, KeyCode::Esc);
    assert!(model.frame.picker.is_none());
    assert_eq!(
        model.focus,
        Focus::Screen(ScreenPart::Rule(RuleStop::Mock(MockStop::Choose)))
    );
    key(&mut model, KeyCode::Enter);
    let picking = model.frame.picker.as_mut().expect("the picker");
    assert!(picking.picker.open_folder(&root));
    key(&mut model, KeyCode::Char('j'));
    key(&mut model, KeyCode::Char(' '));
    assert_eq!(
        draft(&model).target,
        MockTarget::Directory {
            path: root.join("flags").display().to_string()
        }
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_command_bars_file_row_opens_the_picker_and_fills_the_path() {
    let root = tree("bar");
    let mut model = mocks(120, 40, a_mock(), &[("/mocks/a.json", "{}")]);
    ctrl(&mut model, 'k');
    typed(&mut model, "mock api.test/* → ");
    let shape = crate::views::command_bar::shape(&mut model);
    let at = shape
        .rows
        .iter()
        .position(|r| {
            matches!(
                r,
                crate::views::command_bar::Row::Answer(crate::views::command_bar::Answer::File)
            )
        })
        .expect("the file row");
    crate::views::command_bar::click_row(&mut model, at);
    let picking = model.frame.picker.as_mut().expect("the picker");
    assert_eq!(picking.picker.kind, PickKind::File);
    assert!(picking.picker.open_folder(&root));
    key(&mut model, KeyCode::Char('G'));
    key(&mut model, KeyCode::Enter);
    assert!(model.frame.picker.is_none());
    assert!(model.ui.command_open);
    let line = crate::views::command_bar::bar(&mut model).input.clone();
    let path = root.join("checkout-503.http").display().to_string();
    assert!(line.ends_with(&path), "{line}");
    let _ = std::fs::remove_dir_all(root);
}
