//! `MockScreen` of `src/features/mock/MockScreen.tsx`: the Mocks screen on the rule
//! scaffold (`screens::rules`). What a mock matches, what it answers with (a file or a
//! folder, where it is, and the delay), and the file itself in the code editor
//! (`file_card`, MockFileCard.tsx). The file's text is kept here beside the draft, as
//! React keeps it in component state; it is what `extra_dirty` covers.
//!
//! Mounted while Mocks is shown (`window.use_keyed_state`), as React mounts it.

mod file_card;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use gpui::{
    div, font, prelude::*, px, App, Context, Entity, Focusable as _, SharedString, StyledText,
    Subscription, Task, TextRun, WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};
use reroute_core::rules::{MockRule, MockTarget};

use super::rules::{
    last_flows, matcher_fields, plural, rule_screen, specs, RowLines, RuleEditor, RuleEditorEvent,
    RuleScreenProps, Run,
};
use crate::assets;
use crate::bridge::{self, Host};
use crate::commands::Stores;
use crate::model::ui::{ToolDraft, Ui};
use crate::theme::{ActiveTokens as _, Tokens};
use crate::views::code_view::{CodeView, CodeViewEvent, CodeViewOptions};
use crate::widgets::button::button;
use crate::widgets::caption::caption;
use crate::widgets::field::field;
use crate::widgets::segmented::{segmented, SegmentedOption};
use crate::widgets::text_input::{input_state, text_input};
use crate::widgets::tooltip::tooltip;
use reroute_logic::drafts::extension_for;
use reroute_logic::format::format_clock_local;
use reroute_logic::mock_text::{base_name, NEW_FILE_TEMPLATE};
use reroute_logic::tools::mock_target;

use file_card::{file_card, language, FileCard};

/// The screen for the frame, kept while Mocks is shown.
pub fn screen(stores: &Stores, window: &mut Window, cx: &mut App) -> Entity<MockScreen> {
    let stores = Stores::new(&stores.ui, &stores.app, &stores.flows);
    window.use_keyed_state("mock-screen", cx, move |window, cx| {
        MockScreen::new(&stores, window, cx)
    })
}

/// A file or a folder: the two kinds of `MockTarget`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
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

fn path_of(target: &MockTarget) -> &str {
    match target {
        MockTarget::File { path, .. } | MockTarget::Directory { path } => path,
    }
}

/// The second line of a mock in the list: `banner.json`, `flags/ (folder)`,
/// `checkout-503.http · 2000 ms`.
fn target_line(rule: &MockRule) -> String {
    let name = mock_target(rule);
    let kind = match &rule.target {
        MockTarget::Directory { path } if !path.is_empty() => format!("{name} (folder)"),
        _ => name,
    };
    if rule.delay_ms > 0 {
        format!("{kind} · {} ms", rule.delay_ms)
    } else {
        kind
    }
}

fn validate(rule: &MockRule) -> Option<String> {
    if rule.matcher.url.trim().is_empty() {
        return Some("Enter the URL this mock should match".into());
    }
    match &rule.target {
        MockTarget::Directory { path } if path.trim().is_empty() => {
            Some("Choose the folder this mock answers from".into())
        }
        MockTarget::File { path, managed } if !managed && path.is_empty() => {
            Some("Choose the file this mock answers with".into())
        }
        _ => None,
    }
}

/// Digits only: any whole number of milliseconds, from 0
/// (`Number(value.replace(/\D/g, '').slice(0, 9)) || 0`).
fn delay_of(typed: &str) -> u64 {
    let digits: String = typed.chars().filter(char::is_ascii_digit).take(9).collect();
    digits.parse().unwrap_or(0)
}

fn props() -> RuleScreenProps<MockRule> {
    RuleScreenProps {
        title: "Mocks",
        description: "Matching requests never reach the server. Reroute answers from a file.",
        noun: "mock",
        command: "mock <url> → <file | folder>",
        counted: "answered",
        row: Rc::new(|rule, _| RowLines {
            matches: format!("{} {}", rule.matcher.method, rule.matcher.url).into(),
            target: target_line(rule).into(),
            state: None,
        }),
        heading: Rc::new(|rule, t| {
            let url = if rule.matcher.url.is_empty() {
                "new mock".to_string()
            } else {
                rule.matcher.url.clone()
            };
            vec![
                Run::colored(rule.matcher.method.clone(), t.muted),
                Run::plain(format!(" {url}")),
            ]
        }),
        chip: None,
        rail_width: 300.,
    }
}

/// "3 mocks on · 66 flows answered locally", or that the tool is off.
fn status(editor: &RuleEditor<MockRule>, cx: &App) -> String {
    if !editor.tool_enabled(cx) {
        return "mocks are switched off".into();
    }
    let stats = editor.stats().read(cx);
    let live: Vec<&MockRule> = editor.rules(cx).iter().filter(|r| r.enabled).collect();
    let answered: usize = live.iter().map(|rule| stats.stat(&rule.id).count).sum();
    format!(
        "{} on · {} answered locally",
        plural(live.len(), "mock", "mocks"),
        plural(answered, "flow", "flows")
    )
}

type ReadFile = Rc<dyn Fn(String, &mut App) -> Task<Result<String, String>>>;
type WriteFile = Rc<dyn Fn(String, String, String, &mut App) -> Task<Result<String, String>>>;

/// Where the files are read and written: the host's `read_text_file` and
/// `write_mock_file`; in tests, memory.
#[derive(Clone)]
struct Files {
    read: ReadFile,
    /// The rule's id, the text and the extension; resolves to the file's path.
    write: WriteFile,
}

impl Files {
    fn host() -> Self {
        Self {
            read: Rc::new(|path, cx| {
                let read = bridge::host(cx).read_text_file(path);
                cx.spawn(async move |_| read.await)
            }),
            write: Rc::new(|id, content, extension, cx| {
                let write = bridge::host(cx).write_mock_file(id, content, extension);
                cx.spawn(async move |_| write.await)
            }),
        }
    }
}

pub struct MockScreen {
    files: Files,
    editor: Entity<RuleEditor<MockRule>>,
    ui: Entity<Ui>,
    /// The file's text as it is being edited.
    content: String,
    /// The file's text as it is on disk; None when there is no file yet, or it could not
    /// be read.
    disk: Option<String>,
    load_error: Option<String>,
    /// The mock answers with an editor-managed file, whose text is edited here. Kept
    /// beside the draft, which the options below cannot see.
    managed: bool,
    /// Tells a file that is still loading for a rule no longer shown from the one that is.
    loading: u64,
    /// What the other kind of target was before A file / A folder was switched, so
    /// switching back restores it.
    other_target: Option<MockTarget>,
    /// The text written by the save in progress, which is then what is on disk.
    written: Option<String>,
    /// The File field (read-only), the Folder field and Delay, ms.
    file: Entity<InputState>,
    folder: Entity<InputState>,
    delay: Entity<InputState>,
    /// The card's code editor, made again for each rule (MockFileCard is keyed by the
    /// rule) and when the file turns editable or read-only; with the rule and whether it
    /// is editable.
    code: Option<(Entity<CodeView>, String, bool, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

impl MockScreen {
    fn new(stores: &Stores, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let editor = cx.new(|cx| {
            RuleEditor::new(specs::MOCK, stores, cx)
                .validate(|rule, _| validate(rule))
                .prepare(move |rule, cx| prepare(this.clone(), rule, cx))
        });
        let file = cx.new(|cx| {
            let mut state = input_state("", window, cx);
            state.set_readonly(true, cx);
            state
        });
        let folder = cx.new(|cx| input_state("/path/to/folder", window, cx));
        let delay = cx.new(|cx| input_state("", window, cx));
        let _subscriptions = vec![
            cx.observe_in(&editor, window, |this, _, window, cx| {
                this.show_fields(window, cx);
                cx.notify()
            }),
            cx.subscribe_in(
                &editor,
                window,
                |this, _, event: &RuleEditorEvent<MockRule>, _, cx| match event {
                    RuleEditorEvent::Shown { rule, request } => {
                        this.on_show(rule.as_ref(), request.as_ref(), cx)
                    }
                    RuleEditorEvent::Saved(_) => {
                        if let Some(written) = this.written.take() {
                            this.disk = Some(written);
                        }
                        this.sync_dirty(cx);
                    }
                    RuleEditorEvent::Request(_) => {}
                },
            ),
            cx.subscribe(&folder, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let path = input.read(cx).value().to_string();
                    if this.draft_kind(cx) == Some(Kind::Directory) {
                        this.set_target(MockTarget::Directory { path }, cx);
                    }
                }
            }),
            cx.subscribe_in(
                &delay,
                window,
                |this, input, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let delay_ms = delay_of(&input.read(cx).value());
                        this.editor.update(cx, |editor, cx| {
                            editor.edit(|rule| rule.delay_ms = delay_ms, cx)
                        });
                        // The field shows the number, as a controlled input does.
                        this.show_fields(window, cx);
                    }
                },
            ),
        ];
        Self {
            files: Files::host(),
            ui: stores.ui.clone(),
            editor,
            content: String::new(),
            disk: None,
            load_error: None,
            managed: false,
            loading: 0,
            other_target: None,
            written: None,
            file,
            folder,
            delay,
            code: None,
            _subscriptions,
        }
    }

    fn draft_kind(&self, cx: &App) -> Option<Kind> {
        self.editor
            .read(cx)
            .draft()
            .map(|draft| kind_of(&draft.target))
    }

    /// `extraDirty`: only an editor-managed file is edited here; a folder or a file of
    /// your own has nothing unsaved.
    fn sync_dirty(&mut self, cx: &mut Context<Self>) {
        let dirty = self.managed && self.content != self.disk.as_deref().unwrap_or("");
        self.editor
            .update(cx, |editor, cx| editor.set_extra_dirty(dirty, cx));
        cx.notify();
    }

    fn set_content(&mut self, content: String, cx: &mut Context<Self>) {
        self.content = content;
        self.sync_dirty(cx);
    }

    /// `onShow`: the editor shows another rule, or the same one as saved.
    fn on_show(
        &mut self,
        rule: Option<&MockRule>,
        request: Option<&ToolDraft>,
        cx: &mut Context<Self>,
    ) {
        self.loading += 1;
        self.other_target = None;
        self.load_error = None;
        self.disk = None;
        self.managed = rule.is_some_and(|rule| is_managed(&rule.target));
        match (rule, request) {
            (_, Some(ToolDraft::Mock { content, .. })) => self.content = content.clone(),
            (Some(rule), _) => match &rule.target {
                MockTarget::File { path, .. } if path.is_empty() => {
                    self.content = NEW_FILE_TEMPLATE.to_string()
                }
                MockTarget::File { path, .. } => {
                    self.content.clear();
                    self.load(path.clone(), cx);
                }
                MockTarget::Directory { .. } => self.content.clear(),
            },
            (None, _) => self.content.clear(),
        }
        self.sync_dirty(cx);
    }

    fn load(&mut self, path: String, cx: &mut Context<Self>) {
        self.loading += 1;
        let ticket = self.loading;
        let read = (self.files.read)(path, cx);
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                if ticket != this.loading {
                    return;
                }
                match read {
                    Ok(text) => {
                        this.content = text.clone();
                        this.disk = Some(text);
                    }
                    Err(error) => this.load_error = Some(error),
                }
                this.sync_dirty(cx);
            });
        })
        .detach();
    }

    /// Every change of target goes through here, so `managed` follows it.
    fn set_target(&mut self, target: MockTarget, cx: &mut Context<Self>) {
        self.managed = is_managed(&target);
        self.editor.update(cx, |editor, cx| {
            editor.edit(|rule| rule.target = target, cx)
        });
        self.sync_dirty(cx);
    }

    /// A file / A folder. Switching back restores what was there, so a round trip leaves
    /// nothing unsaved.
    fn switch_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let Some(current) = self
            .editor
            .read(cx)
            .draft()
            .map(|draft| draft.target.clone())
        else {
            return;
        };
        if kind_of(&current) == kind {
            return;
        }
        let back = self.other_target.replace(current);
        match kind {
            Kind::Directory => self.set_target(
                back.filter(|b| kind_of(b) == Kind::Directory)
                    .unwrap_or(MockTarget::Directory {
                        path: String::new(),
                    }),
                cx,
            ),
            Kind::File => {
                // A new file starts from the template, as a new mock does.
                if self.content.is_empty() {
                    self.content = NEW_FILE_TEMPLATE.to_string();
                }
                self.set_target(
                    back.filter(|b| kind_of(b) == Kind::File)
                        .unwrap_or(MockTarget::File {
                            path: String::new(),
                            managed: true,
                        }),
                    cx,
                );
            }
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        match self.draft_kind(cx) {
            Some(Kind::File) => self.pick_file(cx),
            Some(Kind::Directory) => self.pick_directory(cx),
            None => {}
        }
    }

    fn pick_file(&mut self, cx: &mut Context<Self>) {
        let picked = Host::pick_file(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Some(path)) = picked.await else {
                return;
            };
            let Ok(read) = this.update(cx, |this, cx| {
                this.loading += 1;
                this.set_target(
                    MockTarget::File {
                        path: path.clone(),
                        managed: false,
                    },
                    cx,
                );
                (this.files.read.clone())(path, cx)
            }) else {
                return;
            };
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok(text) => {
                        this.content = text.clone();
                        this.disk = Some(text);
                        this.load_error = None;
                    }
                    Err(error) => {
                        this.content.clear();
                        this.disk = None;
                        this.load_error = Some(error);
                    }
                }
                this.sync_dirty(cx);
            });
        })
        .detach();
    }

    fn pick_directory(&mut self, cx: &mut Context<Self>) {
        let picked = Host::pick_directory(cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Some(path)) = picked.await {
                let _ = this.update(cx, |this, cx| {
                    this.set_target(MockTarget::Directory { path }, cx)
                });
            }
        })
        .detach();
    }

    /// The fields show the draft, as controlled inputs do.
    fn show_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.editor.read(cx).draft().cloned() else {
            return;
        };
        let set = |input: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut App| {
            if input.read(cx).value() != value {
                let value = value.to_string();
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
        };
        match &draft.target {
            MockTarget::File { path, managed } => {
                set(&self.file, path, window, cx);
                let placeholder = if *managed {
                    "Kept with Reroute's mocks once you save"
                } else {
                    ""
                };
                self.file.update(cx, |input, cx| {
                    input.set_placeholder(placeholder, window, cx)
                });
            }
            MockTarget::Directory { path } => set(&self.folder, path, window, cx),
        }
        set(&self.delay, &draft.delay_ms.to_string(), window, cx);
    }

    /// The card's code editor for the rule shown, made again when the rule or whether
    /// the file is editable changed.
    fn code_view(
        &mut self,
        id: &str,
        editable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<CodeView> {
        let language = language(&self.content);
        let current = self
            .code
            .as_ref()
            .filter(|(_, for_id, for_editable, _)| for_id == id && *for_editable == editable)
            .map(|(code, ..)| code.clone());
        let code = match current {
            Some(code) => code,
            None => {
                let code = cx.new(|cx| {
                    CodeView::new(
                        CodeViewOptions {
                            language,
                            editable,
                            // Escape leaves the body as it leaves the fields above
                            // it; the next one goes back to Capture.
                            passes_escape: true,
                            ..CodeViewOptions::default()
                        },
                        window,
                        cx,
                    )
                });
                let changed = cx.subscribe(&code, |this, _, event: &CodeViewEvent, cx| {
                    let CodeViewEvent::Changed(text) = event;
                    if this.managed {
                        this.set_content(text.clone(), cx);
                    }
                });
                self.code = Some((code.clone(), id.to_string(), editable, changed));
                code
            }
        };
        let content = self.content.clone();
        code.update(cx, |code, cx| {
            code.set_content(&content, language, window, cx)
        });
        code
    }

    fn answer_with(&self, rule: &MockRule, t: &Tokens, cx: &mut Context<Self>) -> gpui::Div {
        let this = cx.weak_entity();
        let target = &rule.target;
        let kind = kind_of(target);
        let path = path_of(target).to_string();
        let titled = |id: &'static str, input: gpui::AnyElement| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .when(!path.is_empty(), |this| this.tooltip(tooltip(path.clone())))
                .child(input)
        };
        let location = match kind {
            Kind::File => field("mock-file-label", "File")
                .focus(self.file.focus_handle(cx))
                .child(titled(
                    "mock-file",
                    text_input(&self.file, false, false, cx).into_any_element(),
                )),
            Kind::Directory => field("mock-folder-label", "Folder")
                .focus(self.folder.focus_handle(cx))
                .child(titled(
                    "mock-folder",
                    text_input(&self.folder, false, false, cx).into_any_element(),
                )),
        }
        .min_w_0()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(300.));

        let on_kind = this.clone();
        let on_choose = this;
        // `<fieldset className="flex min-w-0 flex-col gap-2.5">`, the legend `pb-2`.
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(caption("Answer with").pb(px(8.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(10.))
                    .child(
                        // `flex flex-wrap items-end gap-2.5`
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(10.))
                            .child(
                                div().debug_selector(|| "mock-kind".into()).child(
                                    segmented(
                                        "mock-kind",
                                        vec![
                                            SegmentedOption::new(Kind::File, "A file"),
                                            SegmentedOption::new(Kind::Directory, "A folder"),
                                        ],
                                        kind,
                                        "Answer with",
                                    )
                                    .on_change(
                                        move |kind, _, cx| {
                                            let kind = *kind;
                                            let _ = on_kind
                                                .update(cx, |this, cx| this.switch_kind(kind, cx));
                                        },
                                    ),
                                ),
                            )
                            .child(location)
                            .child(
                                div().debug_selector(|| "mock-choose".into()).child(
                                    button("mock-choose")
                                        .h(px(30.))
                                        .on_click(move |_, _, cx| {
                                            let _ =
                                                on_choose.update(cx, |this, cx| this.choose(cx));
                                        })
                                        .child("Choose…"),
                                ),
                            )
                            .child(
                                field("mock-delay-label", "Delay, ms")
                                    .focus(self.delay.focus_handle(cx))
                                    .flex_none()
                                    .w(px(96.))
                                    .child(
                                        div()
                                            .debug_selector(|| "mock-delay".into())
                                            .child(text_input(&self.delay, false, false, cx)),
                                    ),
                            ),
                    )
                    .when(kind == Kind::Directory, |this| this.child(folder_note(t))),
            )
    }
}

/// How a folder mock picks its file, with the example in mono.
fn folder_note(t: &Tokens) -> gpui::Div {
    let parts: [(&str, bool); 7] = [
        ("The rest of the request's path, after the part the URL matches, picks the file in this folder. A mock for ", false),
        ("https://cdn.example.com/assets/*", true),
        (" answers ", false),
        ("/assets/js/app.js", true),
        (" with ", false),
        ("js/app.js", true),
        (".", false),
    ];
    let mut text = String::new();
    let mut runs = Vec::new();
    for (piece, mono) in parts {
        text.push_str(piece);
        runs.push(TextRun {
            len: piece.len(),
            font: font(if mono { assets::MONO } else { assets::SANS }),
            color: if mono { t.fg } else { t.muted },
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    // `text-[12px] text-muted`, the examples `font-mono text-fg`
    div()
        .text_size(px(12.))
        .text_color(t.muted)
        .child(StyledText::new(text).with_runs(runs))
}

/// `prepare`: an editor-managed file is written before the rule is saved, and the rule
/// takes its path. Reads the text at call time, through the screen.
fn prepare(
    this: WeakEntity<MockScreen>,
    rule: MockRule,
    cx: &mut App,
) -> Task<Result<MockRule, String>> {
    if !is_managed(&rule.target) {
        return Task::ready(Ok(rule));
    }
    let Ok((content, write)) = this.update(cx, |this, _| {
        this.written = Some(this.content.clone());
        (this.content.clone(), this.files.write.clone())
    }) else {
        return Task::ready(Ok(rule));
    };
    let extension = extension_for(&content).to_string();
    let write = write(rule.id.clone(), content, extension, cx);
    cx.spawn(async move |cx| match write.await {
        Ok(path) => Ok(MockRule {
            target: MockTarget::File {
                path,
                managed: true,
            },
            ..rule
        }),
        Err(error) => {
            let _ = this.update(cx, |this, _| this.written = None);
            Err(format!("Could not save the file: {error}"))
        }
    })
}

impl Render for MockScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let (draft, is_new, ui, last) = {
            let editor = self.editor.read(cx);
            let draft = editor.draft().cloned();
            let last = draft.as_ref().map(|draft| {
                if editor.is_new() {
                    Vec::new()
                } else {
                    editor.stats().read(cx).stat(&draft.id).last.clone()
                }
            });
            (draft, editor.is_new(), editor.ui().clone(), last)
        };
        let status = status(self.editor.read(cx), cx);

        let mut screen = rule_screen(&self.editor, props()).status(status);
        if let Some(flows) = last {
            screen = screen.rail(
                last_flows(
                    "Last answered",
                    flows,
                    |flow| {
                        let clock = format_clock_local(flow.started_at);
                        SharedString::from(clock.chars().take(8).collect::<String>())
                    },
                    &ui,
                )
                .note_tagged("Each one opens in capture, tagged", "mock"),
            );
        }
        // The card is not rendered without a file: shown again, its editor starts fresh,
        // as React mounts a new one.
        if !draft
            .as_ref()
            .is_some_and(|draft| matches!(draft.target, MockTarget::File { .. }))
        {
            self.code = None;
        }
        let Some(draft) = draft else {
            return screen;
        };

        let fields = matcher_fields(
            "matcher-mock",
            &self.editor,
            |rule| &rule.matcher,
            |rule, matcher| rule.matcher = matcher,
        )
        .caption(Some("When a request matches"));
        screen = screen.child(fields).child(self.answer_with(&draft, &t, cx));

        if let MockTarget::File { path, managed } = &draft.target {
            let editable = *managed;
            let code = self.code_view(&draft.id, editable, window, cx);
            let this = cx.weak_entity();
            let editor = self.editor.clone();
            let name = base_name(path);
            let card = FileCard {
                name: if name.is_empty() {
                    "new file".into()
                } else {
                    name.into()
                },
                content: self.content.clone(),
                on_change: editable.then(|| {
                    let this = this.clone();
                    Box::new(move |text: String, _: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| this.set_content(text, cx));
                    }) as Box<dyn Fn(String, &mut Window, &mut App)>
                }),
                saved: !is_new && !path.is_empty() && self.disk.as_deref() == Some(&self.content),
                load_error: self.load_error.clone(),
                on_copy_in: Box::new({
                    let this = this.clone();
                    move |_, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.set_target(
                                MockTarget::File {
                                    path: String::new(),
                                    managed: true,
                                },
                                cx,
                            )
                        });
                    }
                }),
                on_save: Box::new(move |_, _, cx| {
                    editor.update(cx, |editor, cx| editor.save(cx).detach())
                }),
                on_toast: Box::new({
                    let ui = self.ui.clone();
                    move |message, _, cx| ui.update(cx, |ui, cx| ui.show_toast(message, cx))
                }),
                code,
            };
            screen = screen.child(file_card(card, window, cx));
        }
        screen
    }
}
