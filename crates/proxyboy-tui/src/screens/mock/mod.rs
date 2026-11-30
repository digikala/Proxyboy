//! `MockScreen` of `crates/proxyboy-app/src/screens/mock/mod.rs` (`MockScreen.tsx`): the
//! Mocks tool's own panel on the rule scaffold (`screens::rules`, WP11). What a mock
//! answers with (a file or a folder, where it is, the delay) and the file itself in the
//! editor (`file_card`, MockFileCard.tsx). The file's text is kept here beside the draft,
//! as the app keeps it; it is what `extra_dirty` covers.
//!
//! An editor-managed file is written before the rule is saved and the rule takes its
//! path (the app's `prepare`). The TUI has no futures in a view: the save is parked here
//! (`park_save`, called by `editor::save`), the file is written with a tagged
//! `WriteMockFileTagged`, and when `MockFileWrittenTagged` arrives the save goes on with
//! the path, or the write's error is said and nothing is saved.
//!
//! What differs from the app, and why:
//! - Choose… opens the picker popup (`widgets::picker`, `pick.rs`): there is no system
//!   open panel in a terminal.
//! - The two choices ("A file" / "A folder", "File holds") are one stop each, Left and
//!   Right choosing, as `widgets::segmented` is everywhere in the TUI.
//! - The tooltips (the path on the location field, "Pretty-print the JSON body" on
//!   Format, a long JSON error) have no hover to show on.
//! - The editor colours the file as the app's (`file_card::language`: the HTTP message's
//!   tokens, else JSON) through `views::code_view::highlight_ranges`, painted again only
//!   when the text changes.

mod file_card;
pub mod pick;
#[cfg(test)]
mod tests;

use std::any::Any;

use crossterm::event::{Event, KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use proxyboy_core::rules::{MockRule, MockTarget};
use proxyboy_logic::drafts::extension_for;
use proxyboy_logic::mock_text::NEW_FILE_TEMPLATE;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::rules::editor::{self, Env};
use super::rules::specs::{self, ToolPanel};
use crate::actions::{self, Action};
use crate::model::frame::Target;
use crate::model::rules::{RuleBase, RuleEditor, RuleHit, RuleStop, Shown, Then};
use crate::model::ui::ToolDraft;
use crate::model::{Focus, Model, ScreenPart};
use crate::msg::{HostRequest, HostResult};
use crate::theme::Theme;
use crate::widgets::button::{button, Button};
use crate::widgets::caption;
use crate::widgets::editor::Editor;
use crate::widgets::field::{field, Field};
use crate::widgets::picker::PickKind;
use crate::widgets::segmented::{segmented, Segmented, SegmentedOption};
use crate::widgets::{is_activate, WidgetEvent};

pub use file_card::{holds, Holds};

/// A file or a folder: the two kinds of `MockTarget`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
}

fn kind_of(target: &MockTarget) -> Kind {
    match target {
        MockTarget::File { .. } => Kind::File,
        MockTarget::Directory { .. } => Kind::Directory,
    }
}

fn is_managed(target: &MockTarget) -> bool {
    matches!(target, MockTarget::File { managed: true, .. })
}

/// Digits only: any whole number of milliseconds, from 0
/// (`Number(value.replace(/\D/g, '').slice(0, 9)) || 0`).
pub fn delay_of(typed: &str) -> u64 {
    let digits: String = typed.chars().filter(char::is_ascii_digit).take(9).collect();
    digits.parse().unwrap_or(0)
}

/// The controls of the panel, in the page's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MockStop {
    /// "A file" / "A folder".
    Kind,
    /// The File field (read-only) or the Folder field.
    Location,
    Choose,
    Delay,
    /// The card's "File holds".
    Holds,
    /// "Copy into the built-in editor", for a file of your own.
    CopyIn,
    /// The file in the editor.
    Code,
    Format,
}

fn stop(s: MockStop) -> RuleStop {
    RuleStop::Mock(s)
}

/// What the panel keeps while Mocks is shown, beside the rule editor.
#[derive(Clone, Debug)]
pub struct MockPanel {
    /// The file's text as it is being edited.
    pub content: String,
    /// The file's text as it is on disk; None when there is no file yet, or it could
    /// not be read.
    pub disk: Option<String>,
    pub load_error: Option<String>,
    /// The mock answers with an editor-managed file, whose text is edited here.
    pub managed: bool,
    /// Tells a file still loading for a rule no longer shown from the one that is.
    loading: u64,
    /// The read waited for: its ticket and path.
    reading: Option<(u64, String)>,
    /// What the other kind of target was before A file / A folder was switched.
    other_target: Option<MockTarget>,
    /// The text written by the save in progress, which is then what is on disk.
    written: Option<String>,
    /// The file write a save waits for, by its tag, and what the save lets go on.
    file_write: Option<(u64, Option<Then>)>,
    /// The file has just been written: the save that follows goes straight on.
    file_ready: bool,
    /// `RuleEditor::shown` when it was last followed (`onShow`).
    seen_shown: u64,
    /// The rule and whether it is editable the editor was made for: the app's card is
    /// keyed by the rule, its code view made again when it turns editable or read-only.
    editor_for: Option<(String, bool)>,
    pub editor: Editor,
    pub kind: Segmented,
    pub file: Field,
    pub folder: Field,
    pub delay: Field,
    pub choose: Button,
    pub holds: Segmented,
    pub copy_in: Button,
    /// Format's place, for a click.
    format_hit: crate::widgets::Hit,
    /// The terminal's rows at the last draw: the editor's height follows them, as the
    /// app's `max(220px, 100vh - 560px)` follows the window.
    screen_rows: u16,
    /// The text the editor's colours were made for.
    painted: Option<String>,
}

impl Default for MockPanel {
    fn default() -> Self {
        Self {
            content: String::new(),
            disk: None,
            load_error: None,
            managed: false,
            loading: 0,
            reading: None,
            other_target: None,
            written: None,
            file_write: None,
            file_ready: false,
            seen_shown: 0,
            editor_for: None,
            editor: Editor::new(""),
            kind: segmented(
                vec![
                    SegmentedOption::new("A file"),
                    SegmentedOption::new("A folder"),
                ],
                0,
                "Answer with",
            ),
            file: field("File"),
            folder: field("Folder").placeholder("/path/to/folder"),
            delay: field("Delay, ms"),
            choose: button("Choose…"),
            holds: segmented(
                vec![
                    SegmentedOption::new("Body only"),
                    SegmentedOption::new("Status, headers and body"),
                ],
                0,
                "File holds",
            )
            .small(true),
            copy_in: button("Copy into the built-in editor")
                .variant(crate::widgets::button::ButtonVariant::Ghost),
            format_hit: crate::widgets::Hit::default(),
            screen_rows: 24,
            painted: None,
        }
    }
}

/// The panel for the scaffold (`RuleSpec::tool_panel` of Mocks).
pub const PANEL: ToolPanel<MockRule> = ToolPanel {
    stops,
    typing,
    sync,
    answered,
    height,
    rows_of,
    draw,
    draw_popups: |_, _, _, _| {},
    key,
    mouse,
    paste,
};

type E = RuleEditor<MockRule>;

fn draft_kind(e: &E) -> Option<Kind> {
    e.draft.as_ref().map(|d| kind_of(&d.target))
}

fn editable(e: &E) -> bool {
    e.draft.as_ref().is_some_and(|d| is_managed(&d.target))
}

// ----------------------------------------------------------------------- the file's text

/// `extraDirty`: only an editor-managed file is edited here; a folder or a file of
/// your own has nothing unsaved.
fn sync_dirty(e: &mut E) {
    let p = &e.mock;
    e.extra_dirty = p.managed && p.content != p.disk.as_deref().unwrap_or("");
}

fn set_content(e: &mut E, env: &mut Env, content: String) {
    e.mock.content = content;
    let text = e.mock.content.clone();
    e.mock.editor.set_text(&text);
    sync_dirty(e);
    *env.dirty = true;
}

/// `onShow`: the editor shows another rule, or the same one as saved.
fn on_show(e: &mut E, env: &mut Env) {
    e.mock.seen_shown = e.shown;
    e.mock.loading += 1;
    e.mock.reading = None;
    e.mock.other_target = None;
    e.mock.load_error = None;
    e.mock.disk = None;
    e.mock.managed = e.draft.as_ref().is_some_and(|d| is_managed(&d.target));
    // A flow action's draft brings the file's text (the answer it mocks).
    let requested = match (&e.request, &e.draft) {
        (Some(request), Some(draft)) if e.is_new => match &request.draft {
            Some(ToolDraft::Mock { rule, content }) if rule.id == draft.id => Some(content.clone()),
            _ => None,
        },
        _ => None,
    };
    let path = match e.draft.as_ref().map(|d| &d.target) {
        Some(MockTarget::File { path, .. }) => Some(path.clone()),
        _ => None,
    };
    e.mock.content = match (requested, path) {
        (Some(content), _) => content,
        (None, Some(path)) if path.is_empty() => NEW_FILE_TEMPLATE.to_string(),
        (None, Some(path)) => {
            load(e, env, path);
            String::new()
        }
        (None, None) => String::new(),
    };
    let text = e.mock.content.clone();
    e.mock.editor.set_text(&text);
    sync_dirty(e);
    *env.dirty = true;
}

/// Reads a file; its answer is `TextFile` for the path.
fn load(e: &mut E, env: &mut Env, path: String) {
    e.mock.loading += 1;
    e.mock.reading = Some((e.mock.loading, path.clone()));
    env.requests.push(HostRequest::ReadTextFile(path));
}

/// Every change of target goes through here, so `managed` follows it.
fn set_target(e: &mut E, env: &mut Env, target: MockTarget) {
    e.mock.managed = is_managed(&target);
    editor::edit(e, env, |rule| rule.target = target);
    sync_dirty(e);
}

/// A file / A folder. Switching back restores what was there, so a round trip leaves
/// nothing unsaved.
pub fn switch_kind(e: &mut E, env: &mut Env, kind: Kind) {
    let Some(current) = e.draft.as_ref().map(|d| d.target.clone()) else {
        return;
    };
    if kind_of(&current) == kind {
        return;
    }
    let back = e.mock.other_target.replace(current);
    match kind {
        Kind::Directory => set_target(
            e,
            env,
            back.filter(|b| kind_of(b) == Kind::Directory)
                .unwrap_or(MockTarget::Directory {
                    path: String::new(),
                }),
        ),
        Kind::File => {
            // A new file starts from the template, as a new mock does.
            if e.mock.content.is_empty() {
                e.mock.content = NEW_FILE_TEMPLATE.to_string();
            }
            set_target(
                e,
                env,
                back.filter(|b| kind_of(b) == Kind::File)
                    .unwrap_or(MockTarget::File {
                        path: String::new(),
                        managed: true,
                    }),
            );
        }
    }
}

/// Choose…: the picker for the kind shown, open near the path the field holds.
fn choose(e: &mut E, env: &mut Env) {
    let Some(draft) = &e.draft else {
        return;
    };
    let (kind, near) = match &draft.target {
        MockTarget::File { path, .. } => (PickKind::File, path.clone()),
        MockTarget::Directory { path } => (PickKind::Folder, path.clone()),
    };
    pick::open(env.frame, kind, &near, pick::PickFor::Mock);
    *env.dirty = true;
}

/// The picker chose `path` for the mock shown (`pick_file`, `pick_directory`).
pub fn picked(model: &mut Model, kind: PickKind, path: String) {
    with_mock(model, |e, env| match kind {
        PickKind::File => {
            set_target(
                e,
                env,
                MockTarget::File {
                    path: path.clone(),
                    managed: false,
                },
            );
            load(e, env, path);
        }
        PickKind::Folder => set_target(e, env, MockTarget::Directory { path }),
    });
}

/// Runs `body` with the Mocks editor when Mocks is shown.
fn with_mock(model: &mut Model, body: impl FnOnce(&mut E, &mut Env)) {
    let now = model.ticks;
    let Model {
        app,
        ui,
        requests,
        rules,
        focus,
        frame,
        flows,
        dirty,
        ..
    } = model;
    let crate::model::rules::RulesState {
        shown,
        next_tag,
        stats,
    } = rules;
    let Some(Shown::Mock(e)) = shown.as_mut() else {
        return;
    };
    let mut env = Env {
        app,
        ui,
        requests,
        next_tag,
        focus,
        frame,
        flows,
        stats,
        dirty,
        now,
    };
    body(e, &mut env);
}

// ------------------------------------------------------------------------- the saving

/// `prepare` of the app, parked: an editor-managed file is written before the rule is
/// saved. Called by `editor::save` for every tool once the draft is valid; `Err` gives
/// `then` back when there is no file to write first (another tool, a folder, a file of
/// your own, or the file just written).
pub fn park_save<T: RuleBase>(
    e: &mut RuleEditor<T>,
    env: &mut Env,
    draft: &T,
    then: Option<Then>,
) -> Result<(), Option<Then>> {
    let Some(rule) = (draft as &dyn Any).downcast_ref::<MockRule>() else {
        return Err(then);
    };
    if !is_managed(&rule.target) {
        return Err(then);
    }
    if std::mem::take(&mut e.mock.file_ready) {
        return Err(then);
    }
    // One write at a time; a second Ctrl+S while it is under way waits for the first.
    if e.mock.file_write.is_some() {
        return Ok(());
    }
    let content = e.mock.content.clone();
    let extension = extension_for(&content).to_string();
    *env.next_tag += 1;
    let tag = *env.next_tag;
    e.mock.written = Some(content.clone());
    e.mock.file_write = Some((tag, then));
    env.requests.push(HostRequest::WriteMockFileTagged(
        rule.id.clone(),
        content,
        extension,
        tag,
    ));
    *env.dirty = true;
    Ok(())
}

/// The host's answers the panel waits for: the file read, the file written.
fn answered(e: &mut E, env: &mut Env, result: &HostResult) {
    match result {
        HostResult::TextFile { path, result } => {
            if e.mock
                .reading
                .as_ref()
                .is_none_or(|(ticket, p)| *ticket != e.mock.loading || p != path)
            {
                return;
            }
            e.mock.reading = None;
            match result {
                Ok(text) => {
                    e.mock.content = text.clone();
                    e.mock.disk = Some(text.clone());
                    e.mock.load_error = None;
                }
                Err(error) => {
                    e.mock.content.clear();
                    e.mock.disk = None;
                    e.mock.load_error = Some(error.clone());
                }
            }
            let text = e.mock.content.clone();
            e.mock.editor.set_text(&text);
            sync_dirty(e);
            *env.dirty = true;
        }
        HostResult::MockFileWrittenTagged(tag, written) => {
            if e.mock.file_write.as_ref().is_none_or(|(t, _)| t != tag) {
                return;
            }
            let Some((_, then)) = e.mock.file_write.take() else {
                return;
            };
            match written {
                Ok(path) => {
                    let path = path.clone();
                    e.mock.disk = e.mock.written.take();
                    if let Some(draft) = &mut e.draft {
                        draft.target = MockTarget::File {
                            path,
                            managed: true,
                        };
                    }
                    sync_dirty(e);
                    e.mock.file_ready = true;
                    editor::save(e, &specs::MOCK, env, then);
                    e.mock.file_ready = false;
                }
                Err(error) => {
                    e.mock.written = None;
                    env.toast(format!("Could not save the file: {error}"));
                }
            }
            *env.dirty = true;
        }
        _ => {}
    }
}

// --------------------------------------------------------------------------- following

/// After the editor's own sync: `onShow`, and the fields show the draft, as controlled
/// inputs do.
fn sync(e: &mut E, env: &mut Env) {
    if e.shown != e.mock.seen_shown {
        on_show(e, env);
    }
    let Some(draft) = e.draft.clone() else {
        e.mock.editor_for = None;
        return;
    };
    match &draft.target {
        MockTarget::File { path, managed } => {
            if e.mock.file.text() != path {
                e.mock.file.set_text(path.clone());
            }
            e.mock.file.placeholder = if *managed {
                "Kept with Proxyboy's mocks once you save".into()
            } else {
                String::new()
            };
            // The editor, made again for another rule or when it turns editable.
            let wanted = (draft.id.clone(), *managed);
            if e.mock.editor_for.as_ref() != Some(&wanted) {
                let focused = e.mock.editor.focused;
                e.mock.editor = Editor::new(&e.mock.content).read_only(!managed);
                e.mock.editor.focused = focused;
                e.mock.painted = None;
                e.mock.editor_for = Some(wanted);
            }
        }
        MockTarget::Directory { path } => {
            if e.mock.folder.text() != path {
                e.mock.folder.set_text(path.clone());
            }
            // The card is not drawn without a file: shown again, its editor starts
            // fresh.
            e.mock.editor_for = None;
        }
    }
    let delay = draft.delay_ms.to_string();
    if e.mock.delay.text() != delay {
        e.mock.delay.set_text(delay);
    }
    e.mock.kind.value = usize::from(kind_of(&draft.target) == Kind::Directory);
    e.mock.holds.value = usize::from(holds(&e.mock.content) == Holds::Message);
    let editable = is_managed(&draft.target);
    for option in &mut e.mock.holds.options {
        option.disabled = !editable;
    }
    sync_dirty(e);
}

fn stops(e: &E) -> Vec<RuleStop> {
    let Some(draft) = &e.draft else {
        return Vec::new();
    };
    let mut out = vec![
        stop(MockStop::Kind),
        stop(MockStop::Location),
        stop(MockStop::Choose),
        stop(MockStop::Delay),
    ];
    if let MockTarget::File { managed, .. } = &draft.target {
        if *managed {
            out.push(stop(MockStop::Holds));
        } else {
            out.push(stop(MockStop::CopyIn));
        }
        out.push(stop(MockStop::Code));
        if *managed {
            out.push(stop(MockStop::Format));
        }
    }
    out
}

fn typing(_: &E, at: RuleStop) -> bool {
    matches!(
        at,
        RuleStop::Mock(MockStop::Location | MockStop::Delay | MockStop::Code)
    )
}

// ---------------------------------------------------------------------------- the layout

/// Where a control of the "Answer with" rows sits, relative to the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Placed {
    stop: MockStop,
    x: u16,
    y: u16,
    w: u16,
}

/// `flex flex-wrap items-end gap-2.5`: the choice, the location (`basis-[300px]`,
/// growing), Choose… and the delay (`w-[96px]`), wrapped as they fit. Every line is two
/// rows, a label over a control; the choice and the button sit on the second. Gives the
/// controls and the rows the lines take.
fn answer_rows(e: &E, width: u16) -> (Vec<Placed>, u16) {
    const GAP: u16 = 2;
    let items = [
        (MockStop::Kind, e.mock.kind.width(), false),
        (MockStop::Location, 24, true),
        (MockStop::Choose, e.mock.choose.width(), false),
        (MockStop::Delay, 12, false),
    ];
    let mut lines: Vec<Vec<(MockStop, u16, bool)>> = vec![Vec::new()];
    let mut used = 0;
    for item in items {
        let line = lines.last_mut().expect("a line");
        let need = if line.is_empty() {
            item.1
        } else {
            used + GAP + item.1
        };
        if !line.is_empty() && need > width {
            lines.push(vec![item]);
            used = item.1.min(width);
        } else {
            line.push(item);
            used = need.min(width);
        }
    }
    let mut placed = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let fixed: u16 = line.iter().map(|(_, w, _)| *w).sum::<u16>()
            + GAP * line.len().saturating_sub(1) as u16;
        let extra = width.saturating_sub(fixed);
        let mut x = 0;
        for (stop, w, grows) in line {
            let w = if *grows { w + extra } else { *w };
            let w = w.min(width.saturating_sub(x));
            placed.push(Placed {
                stop: *stop,
                x,
                y: 2 + 2 * i as u16,
                w,
            });
            x += w + GAP;
        }
    }
    (placed, 1 + 2 * lines.len() as u16)
}

/// The note under a folder: how a folder mock picks its file, the examples in fg.
const FOLDER_NOTE: [(&str, bool); 7] = [
    ("The rest of the request's path, after the part the URL matches, picks the file in this folder. A mock for ", false),
    ("https://cdn.example.com/assets/*", true),
    (" answers ", false),
    ("/assets/js/app.js", true),
    (" with ", false),
    ("js/app.js", true),
    (".", false),
];

/// The note's lines at a width, each a list of (text, in fg). A word may change colour
/// inside it (`js/app.js.`), so words are runs of pieces.
fn folder_note(width: u16) -> Vec<Vec<(String, bool)>> {
    let mut words: Vec<Vec<(String, bool)>> = vec![Vec::new()];
    for (piece, mono) in FOLDER_NOTE {
        for (i, part) in piece.split(' ').enumerate() {
            if i > 0 {
                words.push(Vec::new());
            }
            if !part.is_empty() {
                words
                    .last_mut()
                    .expect("a word")
                    .push((part.to_string(), mono));
            }
        }
    }
    words.retain(|word| !word.is_empty());
    let width = width.max(1) as usize;
    let mut lines: Vec<Vec<(String, bool)>> = vec![Vec::new()];
    let mut used = 0;
    for word in words {
        let w: usize = word.iter().map(|(t, _)| crate::widgets::width(t)).sum();
        let line = lines.last_mut().expect("a line");
        if !line.is_empty() && used + 1 + w > width {
            lines.push(word);
            used = w;
            continue;
        }
        if !line.is_empty() {
            line.push((" ".into(), false));
            used += 1;
        }
        line.extend(word);
        used += w;
    }
    lines
}

/// The rows the editor takes: `max(220px, 100vh - 560px)` at about 18 px a row.
fn editor_rows(e: &E) -> u16 {
    e.mock.screen_rows.saturating_sub(31).max(12)
}

fn height(e: &mut E, _: &mut Env, width: u16) -> u16 {
    let Some(draft) = &e.draft else {
        return 0;
    };
    let (_, answer) = answer_rows(e, width);
    match &draft.target {
        MockTarget::Directory { .. } => answer + 1 + folder_note(width).len() as u16,
        MockTarget::File { .. } => answer + 1 + file_card::height(e, width, editor_rows(e)),
    }
}

fn rows_of(e: &E, at: RuleStop, width: u16) -> Option<(u16, u16)> {
    let RuleStop::Mock(s) = at else {
        return None;
    };
    let (placed, answer) = answer_rows(e, width);
    if let Some(p) = placed.iter().find(|p| p.stop == s) {
        return Some((p.y - 1, p.y + 1));
    }
    let (top, bottom) = file_card::rows_of(e, s, width, editor_rows(e))?;
    Some((answer + 1 + top, answer + 1 + bottom))
}

fn draw(f: &mut Frame, at: Rect, skip: u16, e: &mut E, env: &mut Env, theme: &Theme) {
    e.mock.screen_rows = f.area().height;
    // The panel first, so its controls drawn over it take the clicks.
    env.frame.hit.push(at, Target::Rule(RuleHit::Panel));
    let Some(draft) = e.draft.clone() else {
        return;
    };
    let focus = *env.focus;
    let on = |s: MockStop| focus == Focus::Screen(ScreenPart::Rule(stop(s)));
    let width = at.width;
    // A row of the panel, as it lands on the screen, when it is in view.
    let row_at = |y: u16| -> Option<u16> {
        let y = y.checked_sub(skip)?;
        (y < at.height).then_some(at.y + y)
    };
    if let Some(y) = row_at(0) {
        caption::draw(f, Rect::new(at.x, y, width, 1), "Answer with", theme);
    }
    let (placed, answer) = answer_rows(e, width);
    let p = &mut e.mock;
    p.kind.focused = on(MockStop::Kind);
    p.file.focused = on(MockStop::Location);
    p.folder.focused = on(MockStop::Location);
    p.choose.focused = on(MockStop::Choose);
    p.delay.focused = on(MockStop::Delay);
    for placed in placed {
        let (Some(label_y), Some(control_y)) = (row_at(placed.y - 1), row_at(placed.y)) else {
            continue;
        };
        let rect = Rect::new(at.x + placed.x, label_y, placed.w, 2);
        let control = Rect::new(at.x + placed.x, control_y, placed.w, 1);
        match placed.stop {
            MockStop::Kind => p.kind.draw(f, control, theme),
            MockStop::Location => match kind_of(&draft.target) {
                Kind::File => p.file.draw(f, rect, theme),
                Kind::Directory => p.folder.draw(f, rect, theme),
            },
            MockStop::Choose => p.choose.draw(f, control, theme),
            MockStop::Delay => p.delay.draw(f, rect, theme),
            _ => {}
        }
        let hit = if matches!(placed.stop, MockStop::Location | MockStop::Delay) {
            rect
        } else {
            control
        };
        env.frame
            .hit
            .push(hit, Target::Rule(RuleHit::Stop(stop(placed.stop))));
    }
    match &draft.target {
        MockTarget::Directory { .. } => {
            for (i, line) in folder_note(width).into_iter().enumerate() {
                let Some(y) = row_at(answer + 1 + i as u16) else {
                    continue;
                };
                let spans: Vec<Span> = line
                    .into_iter()
                    .map(|(text, mono)| {
                        Span::styled(
                            text,
                            if mono {
                                theme.text()
                            } else {
                                theme.muted_text()
                            },
                        )
                    })
                    .collect();
                f.render_widget(
                    Paragraph::new(Line::from(spans)),
                    Rect::new(at.x, y, width, 1),
                );
            }
        }
        MockTarget::File { .. } => {
            let top = answer + 1;
            let rows = editor_rows(e);
            file_card::draw(f, at, skip, top, rows, e, env, theme);
        }
    }
}

// ------------------------------------------------------------------------------ input

fn focus_on(env: &mut Env, s: MockStop) {
    *env.focus = Focus::Screen(ScreenPart::Rule(stop(s)));
    *env.dirty = true;
}

/// The Delay field changed: the digits are the draft's delay, the field shows the number.
fn delay_changed(e: &mut E, env: &mut Env) {
    let delay_ms = delay_of(e.mock.delay.text());
    editor::edit(e, env, |rule| rule.delay_ms = delay_ms);
    let shown = delay_ms.to_string();
    if e.mock.delay.text() != shown {
        e.mock.delay.set_text(shown);
    }
}

fn folder_changed(e: &mut E, env: &mut Env) {
    if draft_kind(e) == Some(Kind::Directory) {
        let path = e.mock.folder.text().to_string();
        set_target(e, env, MockTarget::Directory { path });
    }
}

fn holds_chosen(e: &mut E, env: &mut Env, i: usize) {
    if !editable(e) {
        return;
    }
    let next = if i == 1 { Holds::Message } else { Holds::Body };
    if next == holds(&e.mock.content) {
        return;
    }
    let text = match next {
        Holds::Message => proxyboy_logic::mock_text::with_head(&e.mock.content),
        Holds::Body => proxyboy_logic::mock_text::without_head(&e.mock.content),
    };
    set_content(e, env, text);
}

/// Format: pretty-prints the JSON body, or says why not.
fn format(e: &mut E, env: &mut Env) {
    if !editable(e) {
        return;
    }
    match proxyboy_logic::http_message::format_json_body(&e.mock.content) {
        None => env.toast("The body is not valid JSON, so it was left as it is"),
        Some(formatted) if formatted != e.mock.content => set_content(e, env, formatted),
        Some(_) => {}
    }
}

/// Copy into the built-in editor: the file of your own becomes an editor-managed copy.
fn copy_in(e: &mut E, env: &mut Env) {
    set_target(
        e,
        env,
        MockTarget::File {
            path: String::new(),
            managed: true,
        },
    );
}

/// The editor changed the text.
fn code_changed(e: &mut E, env: &mut Env) {
    if e.mock.managed {
        e.mock.content = e.mock.editor.text();
        sync_dirty(e);
    }
    *env.dirty = true;
}

fn key(e: &mut E, env: &mut Env, at: RuleStop, key: &KeyEvent, event: &Event) -> bool {
    let RuleStop::Mock(s) = at else {
        return false;
    };
    let leaves = matches!(key.code, KeyCode::Tab | KeyCode::BackTab);
    // The control with the keyboard is the one focused, whatever was drawn last.
    let p = &mut e.mock;
    p.kind.focused = s == MockStop::Kind;
    p.holds.focused = s == MockStop::Holds;
    p.file.focused = s == MockStop::Location;
    p.folder.focused = s == MockStop::Location;
    p.delay.focused = s == MockStop::Delay;
    match s {
        MockStop::Code => {
            e.mock.editor.focused = true;
            // Ctrl+S here is the editor's own: it saves an editable file, also with
            // nothing unsaved, and in a read-only one it does nothing; either way it is
            // kept from the screen's.
            if actions::is(Action::Save, key) {
                if editable(e) {
                    editor::save(e, &specs::MOCK, env, None);
                }
                *env.dirty = true;
                return true;
            }
            if !e.mock.editor.wants(key) {
                return false;
            }
            if e.mock.editor.handle(event) == Some(WidgetEvent::Changed) {
                code_changed(e, env);
            }
            *env.dirty = true;
            true
        }
        _ if leaves || super::rules::window_key(key) => false,
        MockStop::Location if key.code == KeyCode::Esc => false,
        MockStop::Delay if key.code == KeyCode::Esc => false,
        MockStop::Kind => match e.mock.kind.handle(event) {
            Some(WidgetEvent::Selected(i)) => {
                let kind = if i == 1 { Kind::Directory } else { Kind::File };
                switch_kind(e, env, kind);
                *env.dirty = true;
                true
            }
            _ => false,
        },
        MockStop::Holds => match e.mock.holds.handle(event) {
            Some(WidgetEvent::Selected(i)) => {
                holds_chosen(e, env, i);
                *env.dirty = true;
                true
            }
            _ => false,
        },
        MockStop::Location => {
            if draft_kind(e) == Some(Kind::Directory)
                && e.mock.folder.handle(event) == Some(WidgetEvent::Changed)
            {
                folder_changed(e, env);
            }
            // The File field is read-only: it keeps the keys and changes nothing.
            *env.dirty = true;
            !key.modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL)
        }
        MockStop::Delay => {
            if e.mock.delay.handle(event) == Some(WidgetEvent::Changed) {
                delay_changed(e, env);
            }
            *env.dirty = true;
            !key.modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL)
        }
        MockStop::Choose if is_activate(key) => {
            choose(e, env);
            true
        }
        MockStop::CopyIn if is_activate(key) => {
            copy_in(e, env);
            true
        }
        MockStop::Format if is_activate(key) => {
            format(e, env);
            true
        }
        _ => false,
    }
}

fn mouse(e: &mut E, env: &mut Env, mouse: &MouseEvent, event: &Event) -> bool {
    let at = Position::new(mouse.column, mouse.row);
    // The editor scrolls and selects under the pointer.
    if e.mock.editor_for.is_some()
        && e.mock.editor.rect().contains(at)
        && matches!(
            mouse.kind,
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp | MouseEventKind::Drag(_)
        )
    {
        let _ = e.mock.editor.handle(event);
        *env.dirty = true;
        return true;
    }
    if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
        return false;
    }
    let Some(Target::Rule(RuleHit::Stop(RuleStop::Mock(s)))) = env.frame.hit.at(at) else {
        return false;
    };
    match s {
        MockStop::Kind => {
            if let Some(WidgetEvent::Selected(i)) = e.mock.kind.handle(event) {
                let kind = if i == 1 { Kind::Directory } else { Kind::File };
                switch_kind(e, env, kind);
            }
        }
        MockStop::Holds => {
            if let Some(WidgetEvent::Selected(i)) = e.mock.holds.handle(event) {
                holds_chosen(e, env, i);
            }
        }
        MockStop::Location => {
            focus_on(env, s);
            e.mock.folder.focused = true;
            let _ = e.mock.folder.handle(event);
        }
        MockStop::Delay => {
            focus_on(env, s);
            e.mock.delay.focused = true;
            let _ = e.mock.delay.handle(event);
        }
        MockStop::Code => {
            focus_on(env, s);
            e.mock.editor.focused = true;
            let _ = e.mock.editor.handle(event);
        }
        // Buttons do not take the focus on a press (`prevent_default`).
        MockStop::Choose => choose(e, env),
        MockStop::CopyIn => copy_in(e, env),
        MockStop::Format => format(e, env),
    }
    *env.dirty = true;
    true
}

fn paste(e: &mut E, env: &mut Env, at: RuleStop, text: &str) {
    let event = Event::Paste(text.to_string());
    match at {
        RuleStop::Mock(MockStop::Code) => {
            e.mock.editor.focused = true;
            if e.mock.editor.handle(&event) == Some(WidgetEvent::Changed) {
                code_changed(e, env);
            }
        }
        RuleStop::Mock(MockStop::Location) if draft_kind(e) == Some(Kind::Directory) => {
            e.mock.folder.focused = true;
            if e.mock.folder.handle(&event) == Some(WidgetEvent::Changed) {
                folder_changed(e, env);
            }
        }
        RuleStop::Mock(MockStop::Delay) => {
            e.mock.delay.focused = true;
            if e.mock.delay.handle(&event) == Some(WidgetEvent::Changed) {
                delay_changed(e, env);
            }
        }
        _ => {}
    }
    *env.dirty = true;
}
