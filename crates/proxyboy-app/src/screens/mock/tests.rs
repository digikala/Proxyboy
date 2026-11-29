//! The Mocks screen in a window: the file's text beside the draft, what is unsaved, the
//! file written on save, and the mouse paths, through simulated events.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{FocusHandle, Modifiers, TestAppContext, VisualTestContext};
use proxyboy_core::Rules;

use super::*;
use crate::actions::{NewRule, Save};
use crate::model::app::AppModel;
use crate::model::flows::Flows;
use crate::model::ui::{RuleToolView, ToolTarget};
use crate::screens::rules::editor::Saver;
use crate::screens::rules::screen::{new_rule_from_window, save_from_window};

type Disk = Rc<RefCell<HashMap<String, String>>>;

struct Harness {
    screen: Entity<MockScreen>,
    frame: FocusHandle,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // As `views/frame.rs` does.
        div()
            .key_context("Window")
            .track_focus(&self.frame)
            .on_action(|_: &NewRule, _, cx| new_rule_from_window(cx))
            .on_action(|_: &Save, _, cx| save_from_window(cx))
            .size_full()
            .flex()
            .flex_col()
            .child(self.screen.clone())
    }
}

struct Setup<'a> {
    screen: Entity<MockScreen>,
    stores: Stores,
    disk: Disk,
    /// What a write gets back in place of a path: set, it fails with this.
    fail: Rc<RefCell<Option<String>>>,
    writes: Rc<RefCell<usize>>,
    cx: &'a mut VisualTestContext,
}

fn mock(id: &str, url: &str, target: MockTarget) -> MockRule {
    let mut rule = proxyboy_logic::drafts::new_mock_rule(id.into());
    rule.matcher.url = url.into();
    rule.target = target;
    rule
}

fn managed(path: &str) -> MockTarget {
    MockTarget::File {
        path: path.into(),
        managed: true,
    }
}

fn setup<'a>(
    cx: &'a mut TestAppContext,
    mocks: Vec<MockRule>,
    files: &[(&str, &str)],
) -> Setup<'a> {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::theme::apply(
            crate::theme::ThemeChoice::Theme(crate::theme::ThemeId::Dark),
            cx,
        );
        let bindings = crate::actions::bindings(cx);
        cx.bind_keys(bindings);
        let code = crate::views::code_view::bindings(cx);
        cx.bind_keys(code);
    });
    let ui = cx.new(Ui::new);
    let app = cx.new(|_| AppModel {
        rules: Some(Rules {
            mocks,
            ..Rules::default()
        }),
        ..AppModel::default()
    });
    let flows = cx.new(|_| Flows::default());
    let stores = Stores::new(&ui, &app, &flows);
    let disk: Disk = Rc::new(RefCell::new(
        files
            .iter()
            .map(|(path, text)| (path.to_string(), text.to_string()))
            .collect(),
    ));
    let fail: Rc<RefCell<Option<String>>> = Rc::default();
    let writes: Rc<RefCell<usize>> = Rc::default();
    let files = {
        let (read_disk, write_disk, fail, writes) =
            (disk.clone(), disk.clone(), fail.clone(), writes.clone());
        Files {
            read: Rc::new(move |path, _| {
                Task::ready(
                    read_disk
                        .borrow()
                        .get(&path)
                        .cloned()
                        .ok_or_else(|| format!("No such file: {path}")),
                )
            }),
            write: Rc::new(move |id, content, extension, _| {
                *writes.borrow_mut() += 1;
                if let Some(error) = fail.borrow().clone() {
                    return Task::ready(Err(error));
                }
                let path = format!("/mocks/{id}.{extension}");
                write_disk.borrow_mut().insert(path.clone(), content);
                Task::ready(Ok(path))
            }),
        }
    };
    let screen_stores = Stores::new(&ui, &app, &flows);
    let (harness, cx) = cx.add_window_view(move |window, cx| {
        let screen = cx.new(|cx| {
            let mut screen = MockScreen::new(&screen_stores, window, cx);
            screen.files = files;
            screen
        });
        Harness {
            screen,
            frame: cx.focus_handle(),
        }
    });
    let screen = harness.read_with(cx, |harness, _| harness.screen.clone());
    // Saves as the store does when the engine takes them.
    let saver: Saver = {
        let app = app.clone();
        Rc::new(move |rules, cx| {
            app.update(cx, |app, cx| {
                app.rules = Some(rules);
                cx.notify();
            });
            Task::ready(Ok(()))
        })
    };
    let editor = screen.read_with(cx, |screen, _| screen.editor.clone());
    editor.update(cx, |editor, _| editor.save_with(saver));
    cx.run_until_parked();
    Setup {
        screen,
        stores,
        disk,
        fail,
        writes,
        cx,
    }
}

impl Setup<'_> {
    fn editor(&mut self) -> Entity<RuleEditor<MockRule>> {
        self.screen
            .read_with(self.cx, |screen, _| screen.editor.clone())
    }

    fn content(&mut self) -> String {
        self.screen
            .read_with(self.cx, |screen, _| screen.content.clone())
    }

    fn dirty(&mut self) -> bool {
        let editor = self.editor();
        editor.read_with(self.cx, |editor, cx| editor.dirty(cx))
    }

    fn draft(&mut self) -> MockRule {
        let editor = self.editor();
        editor.read_with(self.cx, |editor, _| editor.draft().cloned().unwrap())
    }

    fn saved(&mut self) -> Vec<MockRule> {
        self.stores
            .app
            .read_with(self.cx, |app, _| app.rules.as_ref().unwrap().mocks.clone())
    }

    fn toast(&mut self) -> Option<String> {
        self.stores
            .ui
            .read_with(self.cx, |ui, _| ui.toast.as_ref().map(|t| t.to_string()))
    }

    fn save(&mut self) {
        let editor = self.editor();
        editor.update(self.cx, |editor, cx| editor.save(cx).detach());
        self.cx.run_until_parked();
    }

    fn click(&mut self, selector: &'static str) {
        let at = self.cx.debug_bounds(selector).expect("on screen").center();
        self.cx.simulate_click(at, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn screen<R>(&mut self, f: impl FnOnce(&mut MockScreen, &mut Context<MockScreen>) -> R) -> R {
        self.screen.update(self.cx, f)
    }
}

#[test]
fn the_delay_keeps_digits_only() {
    assert_eq!(delay_of("2000"), 2000);
    assert_eq!(delay_of("12a3"), 123);
    assert_eq!(delay_of(""), 0);
    assert_eq!(delay_of("ms"), 0);
    assert_eq!(delay_of("1234567890123"), 123_456_789);
}

#[test]
fn the_list_says_what_a_mock_answers_with() {
    let mut rule = mock("a", "api.test/*", managed(""));
    assert_eq!(target_line(&rule), "a new file");
    rule.target = managed("/mocks/banner.json");
    assert_eq!(target_line(&rule), "banner.json");
    rule.target = MockTarget::Directory {
        path: "/srv/flags/".into(),
    };
    assert_eq!(target_line(&rule), "flags/ (folder)");
    rule.target = MockTarget::Directory {
        path: String::new(),
    };
    assert_eq!(target_line(&rule), "a folder");
    rule.target = managed("/mocks/checkout-503.http");
    rule.delay_ms = 2000;
    assert_eq!(target_line(&rule), "checkout-503.http · 2000 ms");
}

#[test]
fn what_cannot_be_saved_is_said() {
    let rule = mock("a", " ", managed(""));
    assert_eq!(
        validate(&rule).as_deref(),
        Some("Enter the URL this mock should match")
    );
    let rule = mock(
        "a",
        "api.test/*",
        MockTarget::Directory { path: " ".into() },
    );
    assert_eq!(
        validate(&rule).as_deref(),
        Some("Choose the folder this mock answers from")
    );
    let rule = mock(
        "a",
        "api.test/*",
        MockTarget::File {
            path: String::new(),
            managed: false,
        },
    );
    assert_eq!(
        validate(&rule).as_deref(),
        Some("Choose the file this mock answers with")
    );
    assert_eq!(validate(&mock("a", "api.test/*", managed(""))), None);
}

#[gpui::test]
fn a_saved_file_is_read_and_its_edits_are_unsaved(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{\"a\": 1}\n")],
    );
    assert_eq!(s.content(), "{\"a\": 1}\n");
    assert!(!s.dirty());
    s.screen(|screen, cx| screen.set_content("{\"a\": 2}\n".into(), cx));
    assert!(s.dirty());
    // Typed back as it was: nothing is unsaved.
    s.screen(|screen, cx| screen.set_content("{\"a\": 1}\n".into(), cx));
    assert!(!s.dirty());
}

#[gpui::test]
fn a_file_that_cannot_be_read_says_why(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/gone.json"))],
        &[],
    );
    assert_eq!(
        s.screen(|screen, _| screen.load_error.clone()).as_deref(),
        Some("No such file: /mocks/gone.json")
    );
    assert_eq!(s.content(), "");
    assert!(!s.dirty());
}

#[gpui::test]
fn a_new_mock_starts_from_the_template_and_is_unsaved(cx: &mut TestAppContext) {
    let mut s = setup(cx, Vec::new(), &[]);
    let editor = s.editor();
    editor.update(s.cx, |editor, cx| editor.create(cx));
    s.cx.run_until_parked();
    assert_eq!(s.content(), NEW_FILE_TEMPLATE);
    assert!(s.dirty());
    // Saved: the file is written with the text, and the rule takes its path.
    editor.update(s.cx, |editor, cx| {
        editor.edit(|rule| rule.matcher.url = "api.test/*".into(), cx)
    });
    s.save();
    let draft = s.draft();
    let path = format!("/mocks/{}.http", draft.id);
    assert_eq!(draft.target, managed(&path));
    assert_eq!(
        s.disk.borrow().get(&path).map(String::as_str),
        Some(NEW_FILE_TEMPLATE)
    );
    assert_eq!(s.saved()[0].target, managed(&path));
    assert!(!s.dirty());
    assert_eq!(
        s.screen(|screen, _| screen.disk.clone()).as_deref(),
        Some(NEW_FILE_TEMPLATE)
    );
}

#[gpui::test]
fn a_mock_from_a_flow_shows_its_answer_and_is_unsaved(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    let answer = "HTTP/1.1 404 Not Found\ncontent-type: application/json\n\n{\"error\": 1}\n";
    let rule = mock("new", "https://api.test/v1/*", managed(""));
    s.stores.ui.update(s.cx, |ui, cx| {
        ui.open_tool_view(
            RuleToolView::Mock,
            ToolTarget {
                draft: Some(ToolDraft::Mock {
                    rule,
                    content: answer.into(),
                }),
                ..ToolTarget::default()
            },
            cx,
        )
    });
    s.cx.run_until_parked();
    assert_eq!(s.draft().id, "new");
    assert_eq!(s.content(), answer);
    assert!(s.dirty());
}

#[gpui::test]
fn a_failed_write_keeps_the_edits_and_says_why(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    s.screen(|screen, cx| screen.set_content("{\"b\": 1}".into(), cx));
    *s.fail.borrow_mut() = Some("the disk is full".into());
    s.save();
    assert_eq!(
        s.toast().as_deref(),
        Some("Could not save the file: the disk is full")
    );
    assert!(s.dirty());
    assert_eq!(s.content(), "{\"b\": 1}");
    assert!(s.screen(|screen, _| screen.written.is_none()));
    assert_eq!(s.disk.borrow().get("/mocks/a.json").unwrap(), "{}");
}

#[gpui::test]
fn a_file_and_back_leaves_nothing_unsaved(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    s.screen(|screen, cx| screen.switch_kind(Kind::Directory, cx));
    assert!(s.dirty());
    assert_eq!(
        s.draft().target,
        MockTarget::Directory {
            path: String::new()
        }
    );
    s.screen(|screen, cx| screen.switch_kind(Kind::File, cx));
    assert_eq!(s.draft().target, managed("/mocks/a.json"));
    assert!(!s.dirty());
}

#[gpui::test]
fn a_folder_is_chosen_by_typing_and_switching_back_keeps_it(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    // A folder: the right half of the choice.
    let bounds = s.cx.debug_bounds("mock-kind").expect("on screen");
    let at = gpui::point(
        bounds.origin.x + bounds.size.width * 0.75,
        bounds.center().y,
    );
    s.cx.simulate_click(at, Modifiers::default());
    s.cx.run_until_parked();
    assert_eq!(
        s.draft().target,
        MockTarget::Directory {
            path: String::new()
        }
    );
    // The file card is gone; the note on folders is there.
    assert!(s.cx.debug_bounds("mock-code").is_none());
    s.click("mock-folder");
    s.cx.simulate_input("/srv/flags");
    s.cx.run_until_parked();
    assert_eq!(
        s.draft().target,
        MockTarget::Directory {
            path: "/srv/flags".into()
        }
    );
    // A file: the left half, and the managed file comes back.
    let bounds = s.cx.debug_bounds("mock-kind").expect("on screen");
    let at = gpui::point(
        bounds.origin.x + bounds.size.width * 0.25,
        bounds.center().y,
    );
    s.cx.simulate_click(at, Modifiers::default());
    s.cx.run_until_parked();
    assert_eq!(s.draft().target, managed("/mocks/a.json"));
    assert!(!s.dirty());
    assert!(s.cx.debug_bounds("mock-code").is_some());
}

#[gpui::test]
fn the_delay_field_takes_digits_and_shows_the_number(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    s.click("mock-delay");
    s.cx.simulate_keystrokes("cmd-a");
    s.cx.simulate_input("25ms");
    s.cx.run_until_parked();
    assert_eq!(s.draft().delay_ms, 25);
    let shown = s.screen(|screen, cx| screen.delay.read(cx).value().to_string());
    assert_eq!(shown, "25");
    assert!(s.dirty());
}

#[gpui::test]
fn a_file_of_your_own_is_shown_and_can_be_copied_in(cx: &mut TestAppContext) {
    let own = MockTarget::File {
        path: "/Users/me/answer.json".into(),
        managed: false,
    };
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", own)],
        &[("/Users/me/answer.json", "[1, 2]")],
    );
    assert_eq!(s.content(), "[1, 2]");
    assert!(!s.dirty());
    // Read-only: no Format, and ⌘S in the viewer saves nothing, even with edits.
    assert!(s.cx.debug_bounds("mock-format").is_none());
    let editor = s.editor();
    editor.update(s.cx, |editor, cx| {
        editor.edit(|rule| rule.matcher.url = "api.test/v2/*".into(), cx)
    });
    focus_code(&mut s);
    s.cx.simulate_keystrokes("cmd-s");
    s.cx.run_until_parked();
    assert!(s.dirty());
    assert_eq!(s.saved()[0].matcher.url, "api.test/*");

    s.click("mock-copy-in");
    assert_eq!(s.draft().target, managed(""));
    assert_eq!(s.content(), "[1, 2]");
    assert!(s.cx.debug_bounds("mock-copy-in").is_none());
    assert!(s.cx.debug_bounds("mock-format").is_some());
    s.save();
    let path = format!("/mocks/{}.json", s.draft().id);
    assert_eq!(s.draft().target, managed(&path));
    assert_eq!(s.disk.borrow().get(&path).unwrap(), "[1, 2]");
    assert!(!s.dirty());
}

fn focus_code(s: &mut Setup) {
    let code = s.screen(|screen, _| screen.code.as_ref().unwrap().0.clone());
    s.cx.update(|window, cx| {
        let editor = code.read(cx).editor().clone();
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    s.cx.run_until_parked();
}

#[gpui::test]
fn save_in_the_editor_writes_the_file(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    focus_code(&mut s);
    s.cx.simulate_keystrokes("cmd-s");
    s.cx.run_until_parked();
    // Once, though the screen listens for ⌘S too; and also with nothing unsaved, as the
    // editor's own key does.
    assert_eq!(*s.writes.borrow(), 1);
    s.cx.simulate_input(" ");
    s.cx.run_until_parked();
    assert!(s.dirty());
    s.cx.simulate_keystrokes("cmd-s");
    s.cx.run_until_parked();
    assert_eq!(*s.writes.borrow(), 2);
    assert!(!s.dirty());
    assert_eq!(
        s.content(),
        s.disk.borrow().get("/mocks/a.json").unwrap().clone()
    );
}

#[gpui::test]
fn format_pretty_prints_the_json_body_or_says_why_not(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{\"a\":[1,2]}")],
    );
    s.click("mock-format");
    assert_eq!(s.content(), "{\n  \"a\": [\n    1,\n    2\n  ]\n}\n");
    assert!(s.dirty());
    s.screen(|screen, cx| screen.set_content("{\"a\":".into(), cx));
    s.cx.run_until_parked();
    s.click("mock-format");
    assert_eq!(
        s.toast().as_deref(),
        Some("The body is not valid JSON, so it was left as it is")
    );
    assert_eq!(s.content(), "{\"a\":");
}

#[gpui::test]
fn file_holds_adds_and_drops_the_head(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    let segment = |s: &mut Setup, at: f32| {
        let bounds = s.cx.debug_bounds("mock-holds").expect("on screen");
        let point = gpui::point(bounds.origin.x + bounds.size.width * at, bounds.center().y);
        s.cx.simulate_click(point, Modifiers::default());
        s.cx.run_until_parked();
    };
    segment(&mut s, 0.75);
    assert_eq!(
        s.content(),
        "HTTP/1.1 200 OK\nContent-Type: application/json\n\n{}"
    );
    segment(&mut s, 0.1);
    assert_eq!(s.content(), "{}");
    assert!(!s.dirty());
}

#[gpui::test]
fn the_editor_starts_fresh_after_a_folder(cx: &mut TestAppContext) {
    let mut s = setup(
        cx,
        vec![mock("a", "api.test/*", managed("/mocks/a.json"))],
        &[("/mocks/a.json", "{}")],
    );
    let id = |s: &mut Setup| {
        s.screen(|screen, _| screen.code.as_ref().map(|(code, ..)| code.entity_id()))
    };
    let before = id(&mut s).expect("an editor");
    s.screen(|screen, cx| screen.switch_kind(Kind::Directory, cx));
    s.cx.run_until_parked();
    assert_eq!(id(&mut s), None);
    s.screen(|screen, cx| screen.switch_kind(Kind::File, cx));
    s.cx.run_until_parked();
    let after = id(&mut s).expect("an editor");
    assert_ne!(before, after);
    assert_eq!(s.content(), "{}");
}
