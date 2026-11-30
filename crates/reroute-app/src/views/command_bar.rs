//! The command bar of `src/components/CommandBar.tsx`: one line that names a verb and
//! what it applies to, with the list under it showing what can go there. The frame makes
//! one while `Ui.command_open` is set and drops it when it closes, so it starts empty
//! each time; `logic::command` says what a line means and `commands.rs` does it.
//!
//! The field is gpui-component's `Input`, holding what follows the verb's tag. Its keys
//! are taken before it sees them (↑, ↓, Enter and Backspace on an empty field by the key
//! whatever the modifiers, as the TSX matches `e.key`; Tab as the field's own action) or
//! after it lets them go (Escape, which it passes on as `Back`), as the TSX's `onKeyDown`
//! on the dialog does.

use std::time::{Duration, Instant};

use futures::FutureExt as _;

use gpui::{
    deferred, div, prelude::*, px, AnyElement, App, Context, Entity, FocusHandle, Focusable as _,
    FontWeight, HighlightStyle, Hsla, Role, ScrollHandle, SharedString, StyledText, Subscription,
    Task, Window,
};
use gpui_base::input::{DiagnosticColors, InputEditorStyle};
use gpui_base::ElementExt as _;
use gpui_component::input::{IndentInline, Input, InputEvent, InputState};
use gpui_component::ActiveTheme as _;
use reroute_core::FlowSummary;

use crate::actions::Back;
use crate::assets;
use crate::bridge::Host;
use crate::commands::{self, run_flow_verb, FlowVerb, Stores};
use crate::model::app::AppModel;
use crate::model::devices::Devices;
use crate::model::flows::Flows;
use crate::model::ui::Ui;
use crate::theme::{ActiveTokens as _, Tokens};
use crate::widgets::caption::tracked;
use crate::widgets::drop_shadow;
use crate::widgets::kbd::kbd;
use crate::widgets::tag::{tag, TagSize};
use reroute_logic::command::{
    complete_word, matching_verbs, next_step, parse_command, stored_pattern, with_slot_value,
    Command, Parsed, SlotKind, Verb, VerbInfo, VERBS,
};
use reroute_logic::suggest::{
    count_matching, suggest_keys, suggest_urls, KeySuggestion, UrlSuggestion, DEFAULT_LIMIT,
};
use reroute_logic::tools::live_rules;

/// The key context of the bar: the ⌥ verbs do not apply in it.
pub const CONTEXT: &str = "CommandBar";

/// Traffic keeps arriving while the bar is open; what it suggests need not follow every
/// batch (`useSteady(version, 1000)`).
const STEADY: Duration = Duration::from_millis(1000);

fn plural(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// How a mock answers: from the last captured answer, a file or a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Captured,
    File,
    Folder,
}

// The artboard names the file ("saved as banner.json"). The engine names an editor-managed
// file after its rule, so no name is promised here.
const ANSWERS: [Answer; 3] = [Answer::Captured, Answer::File, Answer::Folder];

impl Answer {
    fn label(self) -> &'static str {
        match self {
            Answer::Captured => "The last answer the server gave, saved as a file to edit",
            Answer::File => "A file you choose",
            Answer::Folder => "A folder: the rest of the path picks the file",
        }
    }
}

/// One line of the list. Every kind can be reached with ↑ and ↓ and with the mouse.
#[derive(Clone, Debug)]
enum Row {
    /// Something to do with the focused flow: runs at once.
    Flow {
        verb: FlowVerb,
        name: &'static str,
        does: String,
        keys: &'static str,
    },
    /// A verb: Tab starts it, Enter runs it when it needs nothing more.
    Verb(VerbInfo),
    /// What Enter does with input that is no verb: jump to a flow, or find the text.
    /// `None` is the app's own line, `install cli`.
    Enter {
        text: String,
        command: Option<Command>,
    },
    /// An endpoint among the captured flows, for the URL being typed.
    Url(UrlSuggestion),
    /// A key of the script store, for `store <key>`.
    Key(KeySuggestion),
    /// One of the fixed words the slot takes.
    Choice(String),
    /// How a mock answers.
    Answer(Answer),
}

struct Section {
    caption: Option<String>,
    rows: Vec<Row>,
}

/// What the footer says a rule for this URL would do to the flows it matches.
fn would(verb: Verb) -> Option<&'static str> {
    match verb {
        Verb::Mock => Some("would be answered locally"),
        Verb::Redirect => Some("would be sent elsewhere"),
        Verb::Script => Some("would run through a script"),
        _ => None,
    }
}

/// The list for the line as it stands, and what the line means.
struct Shape {
    parsed: Parsed,
    /// The verb is a tag: a space follows its word.
    tagged: bool,
    sections: Vec<Section>,
    /// Lines that only tell what comes next, drawn under the list.
    preview: Vec<Answer>,
    rows: Vec<Row>,
    active: Option<usize>,
    next: Option<String>,
    /// The method of the suggestion the URL came from.
    method: Option<String>,
    url_value: Option<String>,
    matching: Option<String>,
}

pub struct CommandBar {
    ui: Entity<Ui>,
    app: Entity<AppModel>,
    flows: Entity<Flows>,
    devices: Entity<Devices>,
    field: Entity<InputState>,
    /// The whole line, verb included, with arrows as the parser writes them.
    input: String,
    highlight: usize,
    /// Whether ↑ or ↓ chose the highlighted row. Until then Enter takes the line as typed.
    moved: bool,
    /// The suggestion the URL in the line came from: it stands for one method.
    picked: Option<(String, String)>,
    /// The flows the suggestions are worked out from, taken at most once a second.
    steady: Vec<FlowSummary>,
    steady_version: u64,
    steady_gen: u64,
    taken_at: Instant,
    retake: Option<Task<()>>,
    suggestions: Option<(String, u64, Vec<UrlSuggestion>)>,
    /// The store's keys for what is typed, and the store's version they were read at.
    key_suggestions: Option<(String, u64, Vec<KeySuggestion>)>,
    counted: Option<(String, Option<String>, u64, usize)>,
    placeholder: SharedString,
    scroll: ScrollHandle,
    /// Where each row sits among the list's children, for scrolling it into view.
    row_children: Vec<usize>,
    /// Where the focus was when the bar opened; it goes back there when the bar closes.
    pub before: Option<FocusHandle>,
    /// The bar's own focus, taken by a click on its chrome: out of the field, as a web
    /// page's body takes it, and still inside the bar's key context.
    chrome: FocusHandle,
    /// Whether `chrome` has the focus rather than the field.
    chrome_focused: bool,
    _subscriptions: Vec<Subscription>,
}

impl CommandBar {
    pub fn new(
        stores: &Stores,
        devices: Entity<Devices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let before = window.focused(cx);
        let field = cx.new(|cx| InputState::new(window, cx));
        field.update(cx, |field, cx| field.focus(window, cx));
        let field_focus = field.focus_handle(cx);
        let bar = cx.weak_entity();
        let keys_focus = field_focus.clone();
        let _subscriptions = vec![
            // The TSX matches `e.key` whatever the modifiers: ⇧, ⌥ or ⌘ with an arrow still
            // moves the highlight, and ⌥⌫ or ⌘⌫ still turns the tag back into its word. The
            // field binds those to its own actions, so they are taken before it.
            cx.intercept_keystrokes(move |event, window, cx| {
                if !keys_focus.is_focused(window) {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let _ = bar.update(cx, |this, cx| match key {
                    "up" | "down" => {
                        cx.stop_propagation();
                        this.move_by(key == "down", cx);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        this.enter(window, cx);
                    }
                    "backspace" => this.backspace(window, cx),
                    _ => {}
                });
            }),
            cx.on_focus(&field_focus, window, |this, _, _| {
                this.chrome_focused = false
            }),
            cx.observe(&stores.ui, |_, _, cx| cx.notify()),
            cx.observe(&stores.app, |_, _, cx| cx.notify()),
            cx.observe(&devices, |_, _, cx| cx.notify()),
            cx.observe(&stores.flows, |this, _, cx| {
                this.flows_changed(cx);
                cx.notify();
            }),
            cx.subscribe_in(
                &field,
                window,
                |this, field, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let (value, cursor) = {
                            let field = field.read(cx);
                            (field.value().to_string(), field.cursor())
                        };
                        let at = value.get(..cursor).map_or(0, |head| head.chars().count());
                        let from_end = value.chars().count().saturating_sub(at);
                        let line = match this.tag() {
                            Some(len) => format!("{} {value}", &this.input[..len]),
                            None => value,
                        };
                        this.change(&line, from_end, window, cx);
                    }
                },
            ),
        ];
        let mut bar = Self {
            ui: stores.ui.clone(),
            app: stores.app.clone(),
            flows: stores.flows.clone(),
            devices,
            field,
            input: String::new(),
            highlight: 0,
            moved: false,
            picked: None,
            steady: Vec::new(),
            steady_version: 0,
            steady_gen: 0,
            taken_at: Instant::now(),
            retake: None,
            suggestions: None,
            key_suggestions: None,
            counted: None,
            placeholder: SharedString::default(),
            scroll: ScrollHandle::new(),
            row_children: Vec::new(),
            before,
            chrome: cx.focus_handle(),
            chrome_focused: false,
            _subscriptions,
        };
        bar.take_flows(cx);
        bar
    }

    /// Where the bar's focus is: the field's, or the bar's own after a click on its
    /// chrome. When the bar closes with it, the focus goes back to where it was.
    pub fn field_focus(&self, cx: &App) -> FocusHandle {
        if self.chrome_focused {
            self.chrome.clone()
        } else {
            self.field.focus_handle(cx)
        }
    }

    fn stores(&self) -> Stores {
        Stores::new(&self.ui, &self.app, &self.flows)
    }

    // ---- the flows, steadied

    fn take_flows(&mut self, cx: &mut Context<Self>) {
        let flows = self.flows.read(cx);
        if self.steady_gen > 0 && flows.version == self.steady_version {
            return;
        }
        self.steady = flows
            .order
            .iter()
            .filter_map(|id| flows.by_id.get(id).cloned())
            .collect();
        self.steady_version = flows.version;
        self.steady_gen += 1;
        self.taken_at = Instant::now();
    }

    fn flows_changed(&mut self, cx: &mut Context<Self>) {
        if self.retake.is_some() || self.flows.read(cx).version == self.steady_version {
            return;
        }
        let wait = STEADY.saturating_sub(self.taken_at.elapsed());
        self.retake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.retake = None;
                this.take_flows(cx);
                cx.notify();
            });
        }));
    }

    // ---- the line

    /// The length of the verb's word when it is a tag: a space follows it.
    fn tag(&self) -> Option<usize> {
        let verb = parse_command(&self.input).verb?;
        let len = verb.name().len();
        (self.input.get(len..len + 1) == Some(" ")).then_some(len)
    }

    /// Takes a new line: arrows are rewritten as the parser shows them, and the list
    /// starts over. The caret is left `from_end` characters before the end of the line.
    fn change(&mut self, line: &str, from_end: usize, window: &mut Window, cx: &mut Context<Self>) {
        let typed = line.trim_start();
        let text = parse_command(typed).text;
        // Only the arrows are taken from the parser; a space just typed at the end is the
        // user's.
        self.input = if text.trim_end() == typed.trim_end() {
            typed.to_string()
        } else {
            text
        };
        self.highlight = 0;
        self.moved = false;
        let shown = match self.tag() {
            Some(len) => self.input[len + 1..].to_string(),
            None => self.input.clone(),
        };
        self.field.update(cx, |field, cx| {
            if field.value().as_ref() != shown {
                field.set_value(shown.clone(), window, cx);
                let at = shown.chars().count().saturating_sub(from_end);
                field.set_cursor_position(
                    gpui_base::input::Position::new(0, at as u32),
                    window,
                    cx,
                );
            }
        });
        cx.notify();
    }

    /// Puts a value into a slot and leaves the caret at the end of the line.
    fn fill(&mut self, index: usize, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let line = with_slot_value(&self.input, index, value);
        self.change(&line, 0, window, cx);
    }

    fn focused_flow(&self, cx: &App) -> Option<FlowSummary> {
        let id = self.ui.read(cx).focused_id?;
        self.flows.read(cx).by_id.get(&id).cloned()
    }

    fn shape(&mut self, cx: &App) -> Shape {
        let parsed = parse_command(&self.input);
        let verb = parsed.verb;
        let tag = self.tag();
        let tagged = tag.is_some();
        let slot = if tagged {
            parsed.current.and_then(|at| parsed.slots.get(at)).cloned()
        } else {
            None
        };
        let url_value = if tagged {
            parsed
                .slots
                .iter()
                .find(|slot| slot.kind == SlotKind::Url)
                .map(|slot| slot.value.clone())
        } else {
            None
        };
        let method = match (&self.picked, &url_value) {
            (Some((pattern, method)), Some(value)) if value == pattern && method != "ANY" => {
                Some(method.clone())
            }
            _ => None,
        };
        let next = if tagged { next_step(&self.input) } else { None };

        let typed_url = slot
            .as_ref()
            .filter(|slot| slot.kind == SlotKind::Url)
            .map(|slot| slot.value.clone());
        let suggestions = match typed_url {
            None => Vec::new(),
            Some(typed) => {
                let fresh = !matches!(&self.suggestions,
                    Some((at, generation, _)) if *at == typed && *generation == self.steady_gen);
                if fresh {
                    let found = suggest_urls(&self.steady, &typed, DEFAULT_LIMIT);
                    self.suggestions = Some((typed, self.steady_gen, found));
                }
                self.suggestions
                    .as_ref()
                    .map(|(_, _, found)| found.clone())
                    .unwrap_or_default()
            }
        };

        let typed_key = slot
            .as_ref()
            .filter(|slot| slot.kind == SlotKind::Key)
            .map(|slot| slot.value.clone());
        let keys = match typed_key {
            None => Vec::new(),
            Some(typed) => {
                let version = crate::model::store::signal(cx).map_or(0, |s| s.read(cx).version);
                let fresh = !matches!(&self.key_suggestions,
                    Some((at, seen, _)) if *at == typed && *seen == version);
                if fresh {
                    let entries = cx
                        .try_global::<Host>()
                        .map(Host::kv_entries)
                        .unwrap_or_default();
                    let found = suggest_keys(&entries, &typed, DEFAULT_LIMIT);
                    self.key_suggestions = Some((typed, version, found));
                }
                self.key_suggestions
                    .as_ref()
                    .map(|(_, _, found)| found.clone())
                    .unwrap_or_default()
            }
        };

        let mut sections = Vec::new();
        let mut preview = Vec::new();
        if !tagged {
            if self.input.is_empty() {
                if let Some(flow) = self.focused_flow(cx) {
                    let path = flow.path.split('?').next().unwrap_or("");
                    let row = |verb, name, does: String, keys| Row::Flow {
                        verb,
                        name,
                        does,
                        keys,
                    };
                    sections.push(Section {
                        caption: Some(format!(
                            "ON #{} · {} {}{}",
                            flow.id, flow.method, flow.host, path
                        )),
                        rows: vec![
                            row(
                                FlowVerb::Mock,
                                "mock",
                                "Save this answer to a file and reply with it from now on".into(),
                                "⌥S",
                            ),
                            row(
                                FlowVerb::Redirect,
                                "redirect",
                                format!("Send {} somewhere else", flow.host),
                                "⌥R",
                            ),
                            row(
                                FlowVerb::Script,
                                "script",
                                "Change it with JavaScript".into(),
                                "⌥W",
                            ),
                            row(
                                FlowVerb::Diff,
                                "diff",
                                "Compare this body with another flow".into(),
                                "⌥D",
                            ),
                        ],
                    });
                }
            }
            // A verb typed in full, with no space yet, is no longer "matching": it is the
            // one row.
            let verbs: Vec<VerbInfo> = match verb {
                Some(verb) => VERBS.iter().filter(|v| v.verb == verb).copied().collect(),
                None => matching_verbs(&self.input),
            };
            if !verbs.is_empty() {
                sections.push(Section {
                    caption: Some("VERBS".into()),
                    rows: verbs.into_iter().map(Row::Verb).collect(),
                });
            } else if commands::is_install_cli(&self.input) {
                sections.push(Section {
                    caption: None,
                    rows: vec![Row::Enter {
                        text: commands::INSTALL_CLI_LABEL.into(),
                        command: None,
                    }],
                });
            } else {
                match &parsed.command {
                    Some(command @ Command::Jump { id }) => sections.push(Section {
                        caption: None,
                        rows: vec![Row::Enter {
                            text: format!("jump to flow #{id}"),
                            command: Some(command.clone()),
                        }],
                    }),
                    Some(command @ Command::Find { text }) => sections.push(Section {
                        caption: None,
                        rows: vec![Row::Enter {
                            text: format!("find “{text}” in every flow"),
                            command: Some(command.clone()),
                        }],
                    }),
                    _ => {}
                }
            }
        } else if let Some(slot) = &slot {
            let answers: Vec<Answer> = if verb == Some(Verb::Mock) && url_value.is_some() {
                ANSWERS.to_vec()
            } else {
                Vec::new()
            };
            if slot.kind == SlotKind::Url {
                if !suggestions.is_empty() {
                    sections.push(Section {
                        caption: Some("FROM CAPTURED FLOWS".into()),
                        rows: suggestions.into_iter().map(Row::Url).collect(),
                    });
                }
                preview = answers;
            } else if slot.kind == SlotKind::Key && !keys.is_empty() {
                sections.push(Section {
                    caption: Some("FROM THE STORE".into()),
                    rows: keys.into_iter().map(Row::Key).collect(),
                });
            } else if slot.kind == SlotKind::Path && !answers.is_empty() {
                sections.push(Section {
                    caption: Some("THEN ANSWER WITH".into()),
                    rows: answers.into_iter().map(Row::Answer).collect(),
                });
            }
            let typed = slot.value.to_lowercase();
            let words: Vec<Row> = slot
                .choices
                .iter()
                .filter(|word| {
                    let word = word.to_lowercase();
                    word.starts_with(&typed) && word != typed
                })
                .map(|word| Row::Choice(word.clone()))
                .collect();
            if !words.is_empty() {
                sections.push(Section {
                    caption: None,
                    rows: words,
                });
            }
        }
        let rows: Vec<Row> = sections
            .iter()
            .flat_map(|section| section.rows.iter().cloned())
            .collect();
        let active = (!rows.is_empty()).then(|| self.highlight.min(rows.len() - 1));

        // The suggestion Tab would accept, while a URL is being typed: the footer counts
        // for it, not for the half-typed text.
        let offer = match active.map(|at| &rows[at]) {
            Some(Row::Url(suggestion)) => Some(suggestion),
            _ => None,
        };
        let counted = match (&slot, offer) {
            (Some(slot), Some(offer)) if slot.kind == SlotKind::Url => {
                Some((offer.pattern.clone(), Some(offer.method.clone())))
            }
            _ => url_value
                .as_ref()
                .filter(|value| !value.is_empty())
                .map(|value| (stored_pattern(value), method.clone())),
        };
        let matching = match (verb.and_then(would), counted) {
            (Some(would), Some((pattern, method))) => {
                let fresh = !matches!(&self.counted,
                    Some((p, m, generation, _)) if *p == pattern && *m == method && *generation == self.steady_gen);
                if fresh {
                    let count = count_matching(&self.steady, &pattern, method.as_deref());
                    self.counted = Some((pattern, method, self.steady_gen, count));
                }
                let count = self.counted.as_ref().map_or(0, |counted| counted.3);
                Some(format!(
                    "{count} of {} {would}",
                    plural(self.steady.len(), "flow")
                ))
            }
            _ => None,
        };

        Shape {
            parsed,
            tagged,
            sections,
            preview,
            rows,
            active,
            next,
            method,
            url_value,
            matching,
        }
    }

    // ---- acting

    fn close(&mut self, cx: &mut Context<Self>) {
        self.ui.update(cx, |ui, cx| ui.set_command_open(false, cx));
    }

    fn run(&mut self, command: Command, method: Option<String>, cx: &mut Context<Self>) {
        self.close(cx);
        commands::run_command(command, method, &self.stores(), cx);
    }

    fn on_flow(&mut self, verb: FlowVerb, cx: &mut Context<Self>) {
        let flow = self.focused_flow(cx);
        self.close(cx);
        if let Some(flow) = flow {
            run_flow_verb(verb, &flow, &self.ui, cx);
        }
    }

    /// Whether a verb can run as it stands, or has a slot that must be filled first.
    fn needs_more(info: &VerbInfo) -> bool {
        parse_command(info.verb.name())
            .slots
            .iter()
            .any(|slot| !slot.optional)
    }

    /// A mock's answer: the captured one runs the line without a path; the others ask
    /// for the path first.
    fn answer_with(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        let shape = self.shape(cx);
        if answer == Answer::Captured {
            let command = shape
                .url_value
                .and_then(|url| parse_command(&format!("mock {url}")).command);
            if let Some(command) = command {
                self.run(command, shape.method, cx);
            }
            return;
        }
        let Some(current) = shape.parsed.current else {
            return;
        };
        let picked = if answer == Answer::File {
            Host::pick_file(cx).left_future()
        } else {
            Host::pick_directory(cx).right_future()
        };
        cx.spawn_in(window, async move |this, cx| {
            let path = picked.await.ok().flatten();
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(path) = path {
                    this.fill(current, &path, window, cx);
                }
                this.field.update(cx, |field, cx| field.focus(window, cx));
            });
        })
        .detach();
    }

    /// Tab, or a click: the row goes into the line, or runs when it is a thing to do.
    fn accept(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        let shape = self.shape(cx);
        let current = shape.parsed.current.unwrap_or(0);
        match row {
            Row::Flow { verb, .. } => self.on_flow(verb, cx),
            Row::Verb(info) => self.change(&format!("{} ", info.verb.name()), 0, window, cx),
            Row::Enter {
                command: Some(command),
                ..
            } => self.run(command, shape.method, cx),
            Row::Enter { command: None, .. } => {
                self.close(cx);
                commands::install_cli(&self.ui, cx);
            }
            Row::Url(suggestion) => {
                self.picked = Some((suggestion.pattern.clone(), suggestion.method.clone()));
                self.fill(current, &suggestion.pattern, window, cx);
            }
            Row::Key(suggestion) => self.fill(current, &suggestion.key, window, cx),
            Row::Choice(word) => self.fill(current, &word, window, cx),
            Row::Answer(answer) => self.answer_with(answer, window, cx),
        }
    }

    /// Enter on a row: as `accept`, but a verb that needs nothing more runs, and so does
    /// a word that completes the line.
    fn enter_row(&mut self, row: Row, shape: &Shape, window: &mut Window, cx: &mut Context<Self>) {
        if let Row::Verb(info) = &row {
            if !Self::needs_more(info) {
                if let Some(command) = parse_command(info.verb.name()).command {
                    return self.run(command, shape.method.clone(), cx);
                }
            }
        }
        // A key opens at once, even one that reads like the verb's fixed word.
        if let Row::Key(suggestion) = &row {
            let command = Command::Store {
                key: Some(suggestion.key.clone()),
            };
            return self.run(command, None, cx);
        }
        if let Row::Choice(word) = &row {
            let last = shape.parsed.slots.len().checked_sub(1);
            if let Some(current) = shape.parsed.current.filter(|at| Some(*at) == last) {
                let line = with_slot_value(&self.input, current, word);
                if let Some(command) = parse_command(&line).command {
                    return self.run(command, shape.method.clone(), cx);
                }
            }
        }
        self.accept(row, window, cx);
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shape = self.shape(cx);
        let row = shape.active.map(|at| shape.rows[at].clone());
        if !shape.tagged {
            // A verb typed in full that is a whole command by itself runs: `diff` opens
            // Diff. Tab is how to go on to its slots.
            if shape.parsed.verb.is_some() {
                if let Some(command) = shape.parsed.command.clone() {
                    return self.run(command, shape.method.clone(), cx);
                }
            }
            // Otherwise the highlighted row is what Enter means.
            return match row {
                Some(row) => self.enter_row(row, &shape, window, cx),
                None => {
                    if let Some(command) = shape.parsed.command.clone() {
                        self.run(command, shape.method.clone(), cx);
                    }
                }
            };
        }
        // After it, the line as typed comes first, unless a row was chosen with the
        // arrows.
        if let Some(row) = row.clone().filter(|_| self.moved) {
            return self.enter_row(row, &shape, window, cx);
        }
        if let Some(next) = &shape.next {
            return self.change(next, 0, window, cx);
        }
        if let Some(command) = shape.parsed.command.clone() {
            return self.run(command, shape.method.clone(), cx);
        }
        if let Some(row) = row {
            self.enter_row(row, &shape, window, cx);
        }
    }

    fn tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shape = self.shape(cx);
        if let Some(at) = shape.active {
            return self.accept(shape.rows[at].clone(), window, cx);
        }
        if let Some(completed) = complete_word(&self.input) {
            self.change(&completed, 0, window, cx);
        }
    }

    fn move_by(&mut self, down: bool, cx: &mut Context<Self>) {
        let shape = self.shape(cx);
        let (Some(active), len) = (shape.active, shape.rows.len()) else {
            return;
        };
        let to = if down {
            (active + 1) % len
        } else {
            (active + len - 1) % len
        };
        self.highlight = to;
        self.moved = true;
        if let Some(child) = self.row_children.get(to) {
            self.scroll.scroll_to_item(*child);
        }
        cx.notify();
    }

    /// Escape: one step back. An empty line closes the bar; the window's own Escape must
    /// not also leave the view.
    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        // Out of the field the TSX's dialog hears no keys.
        if !self.field.focus_handle(cx).is_focused(window) {
            return;
        }
        if self.input.is_empty() {
            self.close(cx);
        } else {
            self.change("", 0, window, cx);
        }
    }

    /// Nothing left after the verb: the tag turns back into its word, to be edited.
    fn backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tag() {
            Some(len) if self.input.len() == len + 1 => {
                cx.stop_propagation();
                let word = self.input[..len].to_string();
                self.change(&word, 0, window, cx);
            }
            _ => {}
        }
    }

    /// What a verb is doing right now, for the right edge of its row. `on` is what earns
    /// the signal colour.
    fn live_state(&self, verb: Verb, cx: &App) -> Option<(String, bool)> {
        let app = self.app.read(cx);
        let status = app.status.as_ref().map(|status| &status.engine);
        let live = || live_rules(app.rules.as_ref(), status);
        let rules_on = |count: usize| {
            (
                if count > 0 {
                    format!("{count} on")
                } else {
                    "none on".into()
                },
                count > 0,
            )
        };
        Some(match verb {
            Verb::Capture => {
                let capturing = status?.capturing;
                (
                    if capturing { "recording" } else { "paused" }.into(),
                    capturing,
                )
            }
            Verb::Mock => rules_on(live().mock),
            Verb::Redirect => rules_on(live().redirect),
            Verb::Script => rules_on(live().script),
            Verb::Expose => {
                let ports = live().ports.len();
                (
                    if ports > 0 {
                        plural(ports, "port")
                    } else {
                        "no ports".into()
                    },
                    ports > 0,
                )
            }
            Verb::Pair => {
                let devices = self
                    .devices
                    .read(cx)
                    .list
                    .as_ref()
                    .map_or(0, |list| list.devices.len());
                (plural(devices, "device"), false)
            }
            Verb::Trace => (plural(self.flows.read(cx).trace_lines.len(), "line"), false),
            Verb::Store => (plural(cx.try_global::<Host>()?.kv_len(), "key"), false),
            Verb::Skip => (
                plural(
                    app.settings
                        .as_ref()
                        .map_or(0, |settings| settings.ssl_exclude.len()),
                    "host",
                ),
                false,
            ),
            Verb::Delegate => {
                let mcp = app.mcp.as_ref()?;
                let text = if mcp.running {
                    "on"
                } else if mcp.enabled {
                    "not running"
                } else {
                    "off"
                };
                (text.into(), mcp.running)
            }
            Verb::Follow => {
                let follow = self.ui.read(cx).follow;
                (if follow { "on" } else { "off" }.into(), follow)
            }
            _ => return None,
        })
    }

    // ---- drawing

    fn row_content(&self, row: &Row, active: bool, t: &Tokens, cx: &App) -> AnyElement {
        let truncate = |child: AnyElement| {
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(child)
        };
        let fr = |grow: f32| {
            let mut cell = div().min_w_0().flex_basis(px(0.)).flex_shrink(1.);
            cell.style().flex_grow = Some(grow);
            cell
        };
        let line = |height: f32| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(height))
                .text_size(px(13.))
        };
        match row {
            Row::Flow {
                name, does, keys, ..
            } => line(34.)
                .child(
                    div()
                        .w(px(96.))
                        .flex_none()
                        .font_family(assets::MONO)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.signal_fg)
                        .child(*name),
                )
                .child(fr(1.).child(truncate(
                    SharedString::from(does.clone()).into_any_element(),
                )))
                .child(kbd(keys))
                .into_any_element(),
            Row::Verb(info) => {
                let state = self.live_state(info.verb, cx);
                line(34.)
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .font_family(assets::MONO)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(info.verb.name()),
                    )
                    .child(
                        fr(1.1)
                            .font_family(assets::MONO)
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(truncate(info.syntax.into_any_element())),
                    )
                    .child(
                        fr(1.)
                            .text_color(t.muted)
                            .child(truncate(info.does.into_any_element())),
                    )
                    .child(
                        div()
                            .w(px(84.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .font_family(assets::MONO)
                            .text_size(px(11.))
                            .text_color(if state.as_ref().is_some_and(|s| s.1) {
                                t.signal_fg
                            } else {
                                t.faint
                            })
                            .children(state.map(|(text, _)| {
                                truncate(SharedString::from(text).into_any_element())
                            })),
                    )
                    .into_any_element()
            }
            Row::Enter { text, .. } => line(34.)
                .child(
                    div()
                        .w(px(44.))
                        .flex_none()
                        .font_family(assets::MONO)
                        .text_color(t.faint)
                        .child("↵"),
                )
                .child(fr(1.).child(truncate(
                    SharedString::from(text.clone()).into_any_element(),
                )))
                .into_any_element(),
            Row::Url(suggestion) => {
                let (from, to) = suggestion.typed.unwrap_or((0, 0));
                let label = StyledText::new(SharedString::from(suggestion.label.clone()))
                    .with_highlights(
                        (from < to
                            && suggestion.label.is_char_boundary(from)
                            && suggestion.label.is_char_boundary(to))
                        .then(|| {
                            (
                                from..to,
                                HighlightStyle {
                                    color: Some(t.fg),
                                    font_weight: Some(FontWeight::SEMIBOLD),
                                    ..HighlightStyle::default()
                                },
                            )
                        }),
                    );
                let count = if suggestion.below {
                    format!("everything below, {}", plural(suggestion.count, "flow"))
                } else {
                    plural(suggestion.count, "flow")
                };
                line(36.)
                    .font_family(assets::MONO)
                    .child(
                        div()
                            .w(px(52.))
                            .flex_none()
                            .text_color(t.muted)
                            .child(SharedString::from(suggestion.method.clone())),
                    )
                    .child(
                        fr(1.)
                            .text_color(t.muted)
                            .child(truncate(label.into_any_element())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(t.muted)
                            .child(count),
                    )
                    // Keeps its place on every row, so the counts stay in one column.
                    .child(kbd("tab").when(!active, |kbd| kbd.invisible()))
                    .into_any_element()
            }
            Row::Key(suggestion) => {
                let (from, to) = suggestion.typed.unwrap_or((0, 0));
                let key = StyledText::new(SharedString::from(suggestion.key.clone()))
                    .with_highlights((from < to).then(|| {
                        (
                            from..to,
                            HighlightStyle {
                                color: Some(t.fg),
                                font_weight: Some(FontWeight::SEMIBOLD),
                                ..HighlightStyle::default()
                            },
                        )
                    }));
                line(34.)
                    .font_family(assets::MONO)
                    .child(
                        fr(1.)
                            .text_color(t.muted)
                            .child(truncate(key.into_any_element())),
                    )
                    .child(
                        fr(1.2)
                            .text_size(px(12.))
                            .text_color(t.faint)
                            .child(truncate(
                                SharedString::from(suggestion.value.clone()).into_any_element(),
                            )),
                    )
                    .child(kbd("tab").when(!active, |kbd| kbd.invisible()))
                    .into_any_element()
            }
            Row::Choice(word) => line(34.)
                .font_family(assets::MONO)
                .child(SharedString::from(word.clone()))
                .into_any_element(),
            Row::Answer(answer) => line(34.)
                .child(
                    div()
                        .w(px(44.))
                        .flex_none()
                        .font_family(assets::MONO)
                        .text_color(t.faint)
                        .child("→"),
                )
                .child(fr(1.).child(truncate(answer.label().into_any_element())))
                .into_any_element(),
        }
    }

    /// A section's caption. Written in capitals rather than transformed: a host in it
    /// keeps its case.
    fn caption(text: &str, t: &Tokens) -> AnyElement {
        div()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(4.))
            .font_family(assets::MONO)
            .text_size(px(10.))
            .text_color(t.faint)
            .child(tracked(text, px(0.8)))
            .into_any_element()
    }

    /// What goes between sections: `mt-2 border-t border-line pt-0.5`, and `pt-1` before
    /// a section without a caption.
    fn section_top(first: bool, caption: bool, t: &Tokens) -> Option<AnyElement> {
        if first && caption {
            return None;
        }
        Some(
            div()
                .when(!first, |this| {
                    this.mt(px(8.)).border_t_1().border_color(t.line).pt(px(2.))
                })
                .when(!caption, |this| this.pt(px(4.)))
                .into_any_element(),
        )
    }

    /// The verb's grammar under the field: each slot as a chip, the one being typed in
    /// the signal colour.
    fn grammar_line(parsed: &Parsed, t: &Tokens) -> impl IntoElement {
        let current = parsed.current;
        let slot = current.and_then(|at| parsed.slots.get(at));
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .border_y_1()
            .border_color(t.line)
            .bg(t.bg)
            .px(px(16.))
            .py(px(8.))
            .font_family(assets::MONO)
            .text_size(px(12.))
            .text_color(t.faint)
            .child(parsed.verb.map_or("", Verb::name))
            .children(parsed.slots.iter().enumerate().flat_map(|(index, each)| {
                let now = current == Some(index);
                let chip = div()
                    .rounded(px(3.))
                    .border_1()
                    .px(px(6.))
                    .py(px(1.))
                    .border_color(if now { t.signal } else { t.strong })
                    .when(now, |this| this.text_color(t.signal_fg))
                    .child(SharedString::from(each.label.clone()))
                    .into_any_element();
                each.arrow
                    .then(|| div().child("→").into_any_element())
                    .into_iter()
                    .chain(std::iter::once(chip))
            }))
            .children(slot.map(|slot| {
                div().ml_auto().font_family(assets::SANS).child(format!(
                    "Step {} of {}: {}",
                    current.unwrap_or(0) + 1,
                    parsed.slots.len(),
                    slot.question
                ))
            }))
    }

    fn footer(&self, shape: &Shape, t: &Tokens) -> impl IntoElement {
        let fills_in = shape
            .rows
            .iter()
            .any(|row| matches!(row, Row::Url(_) | Row::Choice(_)));
        let mut parts: Vec<AnyElement> = Vec::new();
        let span = |text: &str| {
            div()
                .child(SharedString::from(text.to_string()))
                .into_any_element()
        };
        if shape.tagged {
            if fills_in {
                parts.push(span("tab accept"));
            }
            if shape.next.is_some() {
                parts.push(span("↵ next step"));
            } else if shape.parsed.command.is_some() || !shape.rows.is_empty() {
                parts.push(span("↵ run"));
            }
            if let Some(problem) = &shape.parsed.problem {
                parts.push(
                    div()
                        .id("command-problem")
                        .role(Role::Status)
                        .ml_auto()
                        .text_color(t.err)
                        .child(SharedString::from(problem.clone()))
                        .into_any_element(),
                );
            } else if let Some(matching) = &shape.matching {
                parts.push(
                    div()
                        .id("command-matching")
                        .role(Role::Status)
                        .ml_auto()
                        .text_color(t.signal_fg)
                        .child(SharedString::from(matching.clone()))
                        .into_any_element(),
                );
            }
        } else {
            parts.push(span("↑↓ move"));
            parts.push(span("tab complete"));
            parts.push(span("↵ run"));
            parts.push(
                div()
                    .ml_auto()
                    .child("a number jumps to that flow, anything else searches")
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap_x(px(18.))
            .gap_y(px(6.))
            .border_t_1()
            .border_color(t.line)
            .bg(t.bg)
            .px(px(16.))
            .py(px(10.))
            .font_family(assets::MONO)
            .text_size(px(11.))
            .text_color(t.faint)
            .when(
                !shape.rows.is_empty() || !shape.preview.is_empty(),
                |this| this.mt(px(8.)),
            )
            .children(parts)
    }
}

impl Render for CommandBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens().clone();
        let shape = self.shape(cx);
        let total = self.flows.read(cx).order.len();
        let placeholder: SharedString = if shape.tagged {
            SharedString::default()
        } else {
            format!("Type a verb, or search {}", plural(total, "flow")).into()
        };
        if placeholder != self.placeholder {
            self.placeholder = placeholder.clone();
            self.field.update(cx, |field, cx| {
                field.set_placeholder(placeholder, window, cx)
            });
        }

        // The list, flat, so a row can be scrolled into view by its place.
        let mut children: Vec<AnyElement> = Vec::new();
        let mut row_children = Vec::new();
        let mut index = 0;
        for (at, section) in shape.sections.iter().enumerate() {
            children.extend(Self::section_top(at == 0, section.caption.is_some(), &t));
            if let Some(caption) = &section.caption {
                children.push(Self::caption(caption, &t));
            }
            for row in &section.rows {
                let active = shape.active == Some(index);
                let content = self.row_content(row, active, &t, cx);
                let pick = row.clone();
                let point = index;
                row_children.push(children.len());
                children.push(
                    div()
                        .id(("command-row", index))
                        .role(Role::ListBoxOption)
                        .aria_selected(active)
                        .w_full()
                        .px(px(16.))
                        .when(active, |this| this.bg(t.select))
                        // The field keeps the focus: a click on a row must not take it.
                        .on_any_mouse_down(|_, window, _| window.prevent_default())
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            if this.shape(cx).active != Some(point) {
                                this.highlight = point;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.accept(pick.clone(), window, cx)
                        }))
                        .child(content)
                        .into_any_element(),
                );
                index += 1;
            }
        }
        if !shape.preview.is_empty() {
            if !shape.sections.is_empty() {
                children.extend(Self::section_top(false, true, &t));
            }
            children.push(Self::caption("THEN ANSWER WITH", &t));
            for answer in &shape.preview {
                children.push(
                    div()
                        .px(px(16.))
                        .text_color(t.muted)
                        .child(self.row_content(&Row::Answer(*answer), false, &t, cx))
                        .into_any_element(),
                );
            }
        }
        self.row_children = row_children;

        let grammar = shape.tagged && !shape.parsed.slots.is_empty();
        let viewport = window.viewport_size();
        let width = px(760.).min(viewport.width - px(24.));
        let verb = shape.parsed.verb;

        let panel = div()
            .id("command-bar")
            .key_context(CONTEXT)
            .role(Role::Dialog)
            .aria_label("Command bar")
            .absolute()
            .top(px(8.))
            .left((viewport.width - width) / 2.)
            .w(width)
            .max_h(viewport.height - px(80.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(t.signal)
            .bg(t.menu)
            .shadow(drop_shadow(&t))
            .debug_selector(|| "command-bar".into())
            .track_focus(&self.chrome)
            // Not the backdrop's: the bar stays open. A click on its chrome takes the
            // focus out of the field; the field and the rows keep it where it is.
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                if !window.default_prevented() {
                    window.focus(&this.chrome, cx);
                    this.chrome_focused = true;
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                this.tab(window, cx);
            }))
            .on_action(cx.listener(Self::back))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(50.))
                    .items_center()
                    .gap(px(10.))
                    .px(px(16.))
                    .font_family(assets::MONO)
                    .text_size(px(14.))
                    .when(!grammar, |this| this.border_b_1().border_color(t.line))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.signal_fg)
                            .child("›"),
                    )
                    .children(
                        verb.filter(|_| shape.tagged)
                            .map(|verb| tag(verb.name()).size(TagSize::S14)),
                    )
                    .child(
                        div()
                            .id("command-field")
                            .debug_selector(|| "command-field".into())
                            .flex_1()
                            .min_w_0()
                            // A press in the field keeps or takes the focus there (the
                            // `<input>`); the field does not mark it handled, so the bar
                            // would take it otherwise.
                            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                                let field = this.field.focus_handle(cx);
                                if !field.is_focused(window) {
                                    window.focus(&field, cx);
                                }
                                this.chrome_focused = false;
                                window.prevent_default();
                            }))
                            .child({
                                let input = Input::new(&self.field)
                                    .appearance(false)
                                    .bordered(false)
                                    .aria_label("Command")
                                    .p(px(0.))
                                    .font_family(assets::MONO)
                                    .text_size(px(14.))
                                    .text_color(t.fg);
                                Styled::h(input, px(24.))
                            })
                            // `caret-signal`: the Input paints its caret in the theme's
                            // colour, set again on every render, so it is set here after
                            // that and before the paint.
                            .on_prepaint({
                                let (field, signal) = (self.field.clone(), t.signal);
                                move |_, _, cx| signal_caret(&field, signal, cx)
                            }),
                    )
                    .child(kbd("esc")),
            )
            .when(grammar, |this| {
                this.child(Self::grammar_line(&shape.parsed, &t))
            })
            .child(
                div()
                    .id("command-list")
                    .role(Role::ListBox)
                    .aria_label("What can go here")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(children),
            )
            .child(self.footer(&shape, &t));

        deferred(
            div()
                .id("command-scrim")
                .debug_selector(|| "command-scrim".into())
                .absolute()
                .inset_0()
                .bg(t.scrim)
                .occlude()
                .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                    window.prevent_default();
                    this.close(cx);
                }))
                .child(panel),
        )
        .with_priority(5)
    }
}

/// The editor style gpui-component's `Input` gives the field on every render, with the
/// caret in the signal colour.
fn signal_caret(field: &Entity<InputState>, caret: Hsla, cx: &mut App) {
    let theme = cx.theme();
    let status = &theme.highlight_theme.style.status;
    let style = InputEditorStyle {
        foreground: theme.foreground,
        muted_foreground: theme.muted_foreground,
        // `Theme::editor_background`, which is the crate's own.
        background: theme
            .highlight_theme
            .style
            .editor_background
            .unwrap_or_else(|| theme.input_background()),
        border: theme.border,
        selection: theme.selection,
        caret,
        diagnostics: DiagnosticColors {
            error: status.error(cx),
            warning: status.warning(cx),
            info: status.info(cx),
            hint: status.hint(cx),
        },
        highlight_styles: theme.highlight_theme.clone(),
        editor_invisible: theme.highlight_theme.style.editor_invisible,
        editor_active_line: theme.highlight_theme.style.editor_active_line,
        editor_gutter_background: theme.highlight_theme.style.editor_gutter_background,
        fold_icon_renderer: None,
    };
    field.update(cx, |field, _| field.set_editor_style(style));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use gpui::{point, Modifiers, MouseButton, TestAppContext, VisualTestContext};

    /// A bar open in a window of its own, as the frame makes it.
    fn open(cx: &mut TestAppContext) -> (Entity<CommandBar>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            let dir = std::env::temp_dir().join("reroute-command-bar-test");
            let prefs = Prefs::load(&dir);
            let choice = crate::theme::choice::current_theme_choice(&prefs);
            cx.set_global(prefs);
            crate::theme::apply(choice, cx);
            let bindings = crate::actions::bindings(cx);
            cx.bind_keys(bindings);
        });
        let (app, flows, devices) = cx.update(|cx| {
            (
                cx.new(|_| AppModel::default()),
                cx.new(|_| Flows::default()),
                cx.new(|_| Devices::default()),
            )
        });
        let ui = cx.update(|cx| cx.new(Ui::new));
        let stores = Stores::new(&ui, &app, &flows);
        let (bar, cx) =
            cx.add_window_view(|window, cx| CommandBar::new(&stores, devices, window, cx));
        cx.run_until_parked();
        (bar, cx)
    }

    #[gpui::test]
    fn an_arrow_moves_the_highlight_whatever_the_modifiers(cx: &mut TestAppContext) {
        let (bar, cx) = open(cx);
        for (key, highlight) in [
            ("down", 1),
            ("shift-down", 2),
            ("alt-down", 3),
            ("cmd-up", 2),
        ] {
            cx.simulate_keystrokes(key);
            bar.read_with(cx, |bar, _| {
                assert_eq!(bar.highlight, highlight, "{key}");
                assert!(bar.moved);
            });
        }
    }

    #[gpui::test]
    fn backspace_after_the_tag_turns_it_back_whatever_the_modifiers(cx: &mut TestAppContext) {
        let (bar, cx) = open(cx);
        for key in ["backspace", "alt-backspace", "cmd-backspace"] {
            bar.update_in(cx, |bar, window, cx| bar.change("mock ", 0, window, cx));
            assert_eq!(bar.read_with(cx, |bar, _| bar.tag()), Some(4));
            cx.simulate_keystrokes(key);
            bar.read_with(cx, |bar, _| assert_eq!(bar.input, "mock", "{key}"));
        }
    }

    #[gpui::test]
    fn install_cli_is_one_row_and_enter_says_how_it_went(cx: &mut TestAppContext) {
        use reroute_logic::mock_traffic::{Mock, MockOptions};
        let mock = Mock::new(
            MockOptions {
                quiet: true,
                ..MockOptions::default()
            },
            1_700_000_000_000,
        );
        cx.update(|cx| cx.set_global(crate::bridge::test_host(std::sync::Arc::new(mock))));
        let (bar, cx) = open(cx);
        open_in_ui(&bar, cx);
        bar.update_in(cx, |bar, window, cx| {
            bar.change("Install  cli", 0, window, cx)
        });
        bar.update_in(cx, |bar, _, cx| {
            let shape = bar.shape(cx);
            assert!(matches!(
                &shape.rows[..],
                [Row::Enter { text, command: None }] if text == "Install the reroute command"
            ));
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!command_open(&bar, cx));
        // Under the mock nothing on the machine changes, and the link is named.
        bar.update_in(cx, |bar, _, cx| {
            assert_eq!(
                bar.ui.read(cx).toast.as_ref().map(|t| t.as_ref()),
                Some("Installed /usr/local/bin/reroute")
            );
        });
    }

    #[gpui::test]
    fn store_offers_the_stores_keys_and_enter_on_one_opens_it(cx: &mut TestAppContext) {
        use reroute_logic::mock_traffic::{Mock, MockOptions};
        let mock = Mock::new(
            MockOptions {
                quiet: true,
                ..MockOptions::default()
            },
            1_700_000_000_000,
        );
        let host = crate::bridge::test_host(std::sync::Arc::new(mock));
        // A key that reads like the fixed word: picking it opens it, never clears.
        for (key, value) in [
            ("clear", serde_json::json!(true)),
            ("hits", serde_json::json!(3)),
            ("shared.hits", serde_json::json!({"n": 1})),
        ] {
            host.core.kv_set(key, value, None).unwrap();
        }
        cx.update(|cx| cx.set_global(host));
        let (bar, cx) = open(cx);
        open_in_ui(&bar, cx);
        bar.update_in(cx, |bar, window, cx| bar.change("store ", 0, window, cx));
        bar.update_in(cx, |bar, _, cx| {
            let shape = bar.shape(cx);
            let rows: Vec<String> = shape
                .rows
                .iter()
                .map(|row| match row {
                    Row::Key(key) => format!("key {} = {}", key.key, key.value),
                    Row::Choice(word) => format!("word {word}"),
                    other => format!("{other:?}"),
                })
                .collect();
            assert_eq!(
                rows,
                [
                    "key clear = true",
                    "key hits = 3",
                    r#"key shared.hits = {"n":1}"#,
                    "word clear"
                ]
            );
            assert_eq!(
                bar.live_state(Verb::Store, cx),
                Some(("3 keys".into(), false))
            );
        });
        bar.update_in(cx, |bar, window, cx| bar.change("store hit", 0, window, cx));
        bar.update_in(cx, |bar, _, cx| {
            let keys: Vec<String> = bar
                .shape(cx)
                .rows
                .iter()
                .filter_map(|row| match row {
                    Row::Key(key) => Some(key.key.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(keys, ["hits", "shared.hits"]);
        });
        bar.update_in(cx, |bar, window, cx| bar.change("store cle", 0, window, cx));
        cx.simulate_keystrokes("down");
        cx.simulate_keystrokes("up");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!command_open(&bar, cx));
        bar.update_in(cx, |bar, _, cx| {
            let ui = bar.ui.read(cx);
            assert!(ui.store_open);
            assert_eq!(ui.store_request.as_deref(), Some("clear"));
            assert!(crate::bridge::host(cx).kv_has("clear"));
        });
    }

    fn focus_state(bar: &Entity<CommandBar>, cx: &mut VisualTestContext) -> (bool, bool) {
        bar.update_in(cx, |bar, window, cx| {
            (
                bar.field.focus_handle(cx).is_focused(window),
                bar.chrome_focused,
            )
        })
    }

    fn command_open(bar: &Entity<CommandBar>, cx: &mut VisualTestContext) -> bool {
        bar.update_in(cx, |bar, _, cx| bar.ui.read(cx).command_open)
    }

    fn open_in_ui(bar: &Entity<CommandBar>, cx: &mut VisualTestContext) {
        bar.update_in(cx, |bar, _, cx| {
            bar.ui.update(cx, |ui, cx| ui.set_command_open(true, cx))
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_press_on_the_chrome_takes_the_focus_out_of_the_field(cx: &mut TestAppContext) {
        let (bar, cx) = open(cx);
        open_in_ui(&bar, cx);
        assert_eq!(focus_state(&bar, cx), (true, false));
        let panel = cx.debug_bounds("command-bar").expect("the bar is drawn");
        // The footer, under the list.
        let chrome = panel.bottom_left() + point(px(4.), px(-4.));
        cx.simulate_mouse_down(chrome, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(chrome, MouseButton::Left, Modifiers::default());
        assert_eq!(focus_state(&bar, cx), (false, true));
        // The bar stays open, and keys no longer reach the field: Esc does nothing.
        assert!(command_open(&bar, cx));
        cx.simulate_input("ab");
        cx.simulate_keystrokes("escape");
        bar.read_with(cx, |bar, _| assert_eq!(bar.input, ""));
        assert!(command_open(&bar, cx));
        // Where the focus goes back to when the bar closes is asked of the bar.
        bar.update_in(cx, |bar, _, cx| {
            assert_eq!(bar.field_focus(cx), bar.chrome);
        });
    }

    #[gpui::test]
    fn a_press_in_the_field_keeps_or_takes_the_focus_there(cx: &mut TestAppContext) {
        let (bar, cx) = open(cx);
        open_in_ui(&bar, cx);
        let field = cx
            .debug_bounds("command-field")
            .expect("the field is drawn");
        let panel = cx.debug_bounds("command-bar").expect("the bar is drawn");
        let chrome = panel.bottom_left() + point(px(4.), px(-4.));
        for button in [MouseButton::Left, MouseButton::Right] {
            // Already in the field.
            cx.simulate_mouse_down(field.center(), button, Modifiers::default());
            cx.simulate_mouse_up(field.center(), button, Modifiers::default());
            assert_eq!(focus_state(&bar, cx), (true, false), "{button:?}");
            // Back from the chrome.
            cx.simulate_mouse_down(chrome, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(chrome, MouseButton::Left, Modifiers::default());
            assert_eq!(focus_state(&bar, cx), (false, true));
            cx.simulate_mouse_down(field.center(), button, Modifiers::default());
            cx.simulate_mouse_up(field.center(), button, Modifiers::default());
            assert_eq!(focus_state(&bar, cx), (true, false), "{button:?}");
        }
        // Typing lands in the field.
        cx.simulate_input("find");
        bar.read_with(cx, |bar, _| assert_eq!(bar.input, "find"));
        assert!(command_open(&bar, cx));
    }

    #[gpui::test]
    fn any_press_on_the_backdrop_closes_the_bar(cx: &mut TestAppContext) {
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let (bar, cx) = open(cx);
            open_in_ui(&bar, cx);
            let scrim = cx
                .debug_bounds("command-scrim")
                .expect("the backdrop is drawn");
            let outside = scrim.bottom_right() + point(px(-4.), px(-4.));
            cx.simulate_mouse_down(outside, button, Modifiers::default());
            assert!(!command_open(&bar, cx), "{button:?}");
        }
    }
}
