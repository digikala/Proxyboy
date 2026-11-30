//! The command bar, from `crates/reroute-app/src/views/command_bar.rs`
//! (`src/components/CommandBar.tsx`): one line that names a verb and what it applies to,
//! with the list under it showing what can go there. The frame opens it on Ctrl+K or a
//! click on the command field and drops it when it closes, so it starts empty each time;
//! `reroute_logic::command` says what a line means and `commands.rs` does it.
//!
//! The panel sits under the top bar (`top-2`, 760px wide at most, a `border-signal`
//! frame): the field with the verb's tag, the grammar line while a verb takes places,
//! the list (the focused flow's actions, the verbs with their live state, URL
//! suggestions with their counts, a slot's words, how a mock answers) and the footer.
//!
//! Keys, as the app's bar takes them: Up and Down move the highlight whatever the
//! modifiers, Enter runs, Tab completes or accepts the highlighted row, Backspace on an
//! empty field turns the tag back into its word, Esc clears the line and then closes.
//! Everything else edits the field (tui-input). A click on a row accepts it.
//!
//! Where the app differs by necessity:
//! - The app's `↑↓`, `↵` and `tab`/`esc` key captions are written `up down`, `enter`,
//!   `tab`, `esc`, and the field's `›` is `>` (D7 has no arrows but `→`).
//! - "A file you choose" and "A folder" open the picker popup (`widgets::picker`, WP12)
//!   in place of the system's panel; the path chosen goes into the line.
//! - The app keeps no history of the lines run, so Up and Down only move the highlight.
//! - `quit` is the terminal's own line (PLAN.md section 4): it shows as "Quit Reroute"
//!   and Enter quits, in place of the menu bar's item. `install cli` is another such
//!   line: "Install the reroute command", the Connect screen's button.

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;
use tui_input::backend::crossterm::to_input_request;
use tui_input::{Input, InputRequest};

use reroute_logic::command::{
    complete_word, matching_verbs, next_step, parse_command, stored_pattern, with_slot_value,
    Command, Parsed, SlotKind, Verb, VerbInfo, VERBS,
};
use reroute_logic::suggest::{
    count_matching, suggest_keys, suggest_urls, KeySuggestion, UrlSuggestion, DEFAULT_LIMIT,
};
use reroute_logic::tools::live_rules;

use crate::actions::{self, Action};
use crate::commands::{self, FlowVerb};
// The tests compare the quit row with it.
#[cfg(test)]
use crate::commands::QUIT_LABEL;
use crate::model::command::Bar;
use crate::model::frame::Target;
use crate::model::{Focus, Model};
use crate::theme::Theme;
use crate::widgets::kbd::kbd;
use crate::widgets::tag::{tag, tag_width};
use crate::widgets::{fit, truncate, width};

fn plural(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// How a mock answers: from the last captured answer, a file or a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Captured,
    File,
    Folder,
}

const ANSWERS: [Answer; 3] = [Answer::Captured, Answer::File, Answer::Folder];

impl Answer {
    pub fn label(self) -> &'static str {
        match self {
            Answer::Captured => "The last answer the server gave, saved as a file to edit",
            Answer::File => "A file you choose",
            Answer::Folder => "A folder: the rest of the path picks the file",
        }
    }
}

/// One line of the list. Every kind can be reached with Up and Down and with the mouse.
#[derive(Clone, Debug)]
pub enum Row {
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
    /// `None` is a terminal line (`quit`, `install cli`).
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

pub struct Section {
    pub caption: Option<String>,
    pub rows: Vec<Row>,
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
pub struct Shape {
    pub parsed: Parsed,
    /// The verb is a tag: a space follows its word.
    pub tagged: bool,
    pub sections: Vec<Section>,
    /// Lines that only tell what comes next, drawn under the list.
    pub preview: Vec<Answer>,
    pub rows: Vec<Row>,
    pub active: Option<usize>,
    pub next: Option<String>,
    /// The method of the suggestion the URL came from.
    pub method: Option<String>,
    pub url_value: Option<String>,
    pub matching: Option<String>,
}

// ------------------------------------------------------------------------- the line

/// The bar of the model, made when missing (the frame opened it).
pub fn bar(model: &mut Model) -> &mut Bar {
    let (flows, now) = (&model.flows, model.ticks);
    model
        .command
        .bar
        .get_or_insert_with(|| Bar::new(flows, now))
}

/// The frame opened or closed the bar: a new one starts empty, a closed one is dropped.
pub fn opened(model: &mut Model, open: bool) {
    model.command.bar = open.then(|| Bar::new(&model.flows, model.ticks));
}

/// The length of the verb's word when it is a tag: a space follows it.
fn tag_len(input: &str) -> Option<usize> {
    let verb = parse_command(input).verb?;
    let len = verb.name().len();
    (input.get(len..len + 1) == Some(" ")).then_some(len)
}

/// Takes a new line: arrows are rewritten as the parser shows them, and the list starts
/// over. The cursor is left `from_end` characters before the end of the line.
pub fn change(model: &mut Model, line: &str, from_end: usize) {
    let bar = bar(model);
    let typed = line.trim_start();
    let text = parse_command(typed).text;
    // Only the arrows are taken from the parser; a space just typed at the end is the
    // user's.
    bar.input = if text.trim_end() == typed.trim_end() {
        typed.to_string()
    } else {
        text
    };
    bar.highlight = 0;
    bar.moved = false;
    bar.scroll = 0;
    let shown = match tag_len(&bar.input) {
        Some(len) => bar.input[len + 1..].to_string(),
        None => bar.input.clone(),
    };
    if bar.field.value() != shown {
        let at = shown.chars().count().saturating_sub(from_end);
        bar.field = Input::new(shown).with_cursor(at);
    }
    model.dirty = true;
}

/// Puts a value into a slot and leaves the cursor at the end of the line.
fn fill(model: &mut Model, index: usize, value: &str) {
    let line = with_slot_value(&bar(model).input, index, value);
    change(model, &line, 0);
}

fn focused_flow(model: &Model) -> Option<reroute_core::FlowSummary> {
    let id = model.ui.focused_id?;
    model.flows.by_id.get(&id).cloned()
}

pub fn shape(model: &mut Model) -> Shape {
    let focused = focused_flow(model);
    let Model { command, store, .. } = model;
    let bar = command.bar.get_or_insert_with(Bar::default);
    let parsed = parse_command(&bar.input);
    let verb = parsed.verb;
    let tagged = tag_len(&bar.input).is_some();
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
    let method = match (&bar.picked, &url_value) {
        (Some((pattern, method)), Some(value)) if value == pattern && method != "ANY" => {
            Some(method.clone())
        }
        _ => None,
    };
    let next = if tagged { next_step(&bar.input) } else { None };

    let typed_url = slot
        .as_ref()
        .filter(|slot| slot.kind == SlotKind::Url)
        .map(|slot| slot.value.clone());
    let suggestions = match typed_url {
        None => Vec::new(),
        Some(typed) => {
            let fresh = !matches!(&bar.suggestions,
                Some((at, generation, _)) if *at == typed && *generation == bar.steady_gen);
            if fresh {
                let found = suggest_urls(&bar.steady, &typed, DEFAULT_LIMIT);
                bar.suggestions = Some((typed, bar.steady_gen, found));
            }
            bar.suggestions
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
            let fresh = !matches!(&bar.key_suggestions,
                Some((at, seen, _)) if *at == typed && *seen == store.version);
            if fresh {
                let found = suggest_keys(store.entries(), &typed, DEFAULT_LIMIT);
                bar.key_suggestions = Some((typed, store.version, found));
            }
            bar.key_suggestions
                .as_ref()
                .map(|(_, _, found)| found.clone())
                .unwrap_or_default()
        }
    };

    let mut sections = Vec::new();
    let mut preview = Vec::new();
    if !tagged {
        if bar.input.is_empty() {
            if let Some(flow) = focused {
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
        // A verb typed in full, with no space yet, is no longer "matching": it is the one
        // row.
        let verbs: Vec<VerbInfo> = match verb {
            Some(verb) => VERBS.iter().filter(|v| v.verb == verb).copied().collect(),
            None => matching_verbs(&bar.input),
        };
        if !verbs.is_empty() {
            sections.push(Section {
                caption: Some("VERBS".into()),
                rows: verbs.into_iter().map(Row::Verb).collect(),
            });
        } else if let Some(line) = commands::terminal_line(&bar.input) {
            sections.push(Section {
                caption: None,
                rows: vec![Row::Enter {
                    text: line.label().into(),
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
                        // The app's curly quotes are outside the glyphs of D7.
                        text: format!("find \"{text}\" in every flow"),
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
    let active = (!rows.is_empty()).then(|| bar.highlight.min(rows.len() - 1));

    // The suggestion Tab would accept, while a URL is being typed: the footer counts for
    // it, not for the half-typed text.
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
            let fresh = !matches!(&bar.counted,
                Some((p, m, generation, _)) if *p == pattern && *m == method && *generation == bar.steady_gen);
            if fresh {
                let count = count_matching(&bar.steady, &pattern, method.as_deref());
                bar.counted = Some((pattern, method, bar.steady_gen, count));
            }
            let count = bar.counted.as_ref().map_or(0, |counted| counted.3);
            Some(format!(
                "{count} of {} {would}",
                plural(bar.steady.len(), "flow")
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

// ------------------------------------------------------------------------- acting

fn close(model: &mut Model) {
    super::frame::set_command_open(model, false);
}

/// Closes the bar, then runs the command, so that a command that moves the focus (find)
/// has the last word.
fn run(model: &mut Model, command: Command, method: Option<String>) {
    close(model);
    commands::run_command(model, command, method);
}

fn on_flow(model: &mut Model, verb: FlowVerb) {
    let flow = focused_flow(model);
    close(model);
    if let Some(flow) = flow {
        commands::run_flow_verb(model, verb, flow.id);
    }
}

/// Whether a verb can run as it stands, or has a slot that must be filled first.
fn needs_more(info: &VerbInfo) -> bool {
    parse_command(info.verb.name())
        .slots
        .iter()
        .any(|slot| !slot.optional)
}

/// A mock's answer: the captured one runs the line without a path; the others ask for
/// the path first, in the picker (WP12), which puts it into the line.
fn answer_with(model: &mut Model, answer: Answer) {
    let shape = shape(model);
    if answer == Answer::Captured {
        let command = shape
            .url_value
            .and_then(|url| parse_command(&format!("mock {url}")).command);
        if let Some(command) = command {
            run(model, command, shape.method);
        }
        return;
    }
    let Some(current) = shape.parsed.current else {
        return;
    };
    let kind = if answer == Answer::File {
        crate::widgets::picker::PickKind::File
    } else {
        crate::widgets::picker::PickKind::Folder
    };
    use crate::screens::mock::pick;
    pick::open(
        &mut model.frame,
        kind,
        "",
        pick::PickFor::CommandBar(current),
    );
    model.dirty = true;
}

/// The picker chose `path` for the slot at `index`; the field keeps the keyboard.
pub fn picked(model: &mut Model, index: usize, path: &str) {
    if model.ui.command_open {
        fill(model, index, path);
    }
}

/// Tab, or a click: the row goes into the line, or runs when it is a thing to do.
fn accept(model: &mut Model, row: Row) {
    let shape = shape(model);
    let current = shape.parsed.current.unwrap_or(0);
    match row {
        Row::Flow { verb, .. } => on_flow(model, verb),
        Row::Verb(info) => change(model, &format!("{} ", info.verb.name()), 0),
        Row::Enter { command, .. } => match command {
            Some(command) => run(model, command, shape.method),
            None => {
                let line = model
                    .command
                    .bar
                    .as_ref()
                    .and_then(|bar| commands::terminal_line(&bar.input));
                close(model);
                if let Some(line) = line {
                    commands::run_terminal_line(model, line);
                }
            }
        },
        Row::Url(suggestion) => {
            bar(model).picked = Some((suggestion.pattern.clone(), suggestion.method.clone()));
            fill(model, current, &suggestion.pattern);
        }
        Row::Key(suggestion) => fill(model, current, &suggestion.key),
        Row::Choice(word) => fill(model, current, &word),
        Row::Answer(answer) => answer_with(model, answer),
    }
}

/// Enter on a row: as `accept`, but a verb that needs nothing more runs, and so does a
/// word that completes the line.
fn enter_row(model: &mut Model, row: Row, shape: &Shape) {
    if let Row::Verb(info) = &row {
        if !needs_more(info) {
            if let Some(command) = parse_command(info.verb.name()).command {
                return run(model, command, shape.method.clone());
            }
        }
    }
    // A key opens at once, even one that reads like the verb's fixed word.
    if let Row::Key(suggestion) = &row {
        let command = Command::Store {
            key: Some(suggestion.key.clone()),
        };
        return run(model, command, None);
    }
    if let Row::Choice(word) = &row {
        let last = shape.parsed.slots.len().checked_sub(1);
        if let Some(current) = shape.parsed.current.filter(|at| Some(*at) == last) {
            let line = with_slot_value(&bar(model).input, current, word);
            if let Some(command) = parse_command(&line).command {
                return run(model, command, shape.method.clone());
            }
        }
    }
    accept(model, row);
}

pub fn enter(model: &mut Model) {
    let shape = shape(model);
    let row = shape.active.map(|at| shape.rows[at].clone());
    if !shape.tagged {
        // A verb typed in full that is a whole command by itself runs: `diff` opens Diff.
        // Tab is how to go on to its slots.
        if shape.parsed.verb.is_some() {
            if let Some(command) = shape.parsed.command.clone() {
                return run(model, command, shape.method.clone());
            }
        }
        // Otherwise the highlighted row is what Enter means.
        return match row {
            Some(row) => enter_row(model, row, &shape),
            None => {
                if let Some(command) = shape.parsed.command.clone() {
                    run(model, command, shape.method.clone());
                }
            }
        };
    }
    // After it, the line as typed comes first, unless a row was chosen with the arrows.
    let moved = bar(model).moved;
    if let Some(row) = row.clone().filter(|_| moved) {
        return enter_row(model, row, &shape);
    }
    if let Some(next) = &shape.next {
        return change(model, next, 0);
    }
    if let Some(command) = shape.parsed.command.clone() {
        return run(model, command, shape.method.clone());
    }
    if let Some(row) = row {
        enter_row(model, row, &shape);
    }
}

pub fn tab(model: &mut Model) {
    let shape = shape(model);
    if let Some(at) = shape.active {
        return accept(model, shape.rows[at].clone());
    }
    if let Some(completed) = complete_word(&bar(model).input) {
        change(model, &completed, 0);
    }
}

pub fn move_by(model: &mut Model, down: bool) {
    let shape = shape(model);
    let (Some(active), len) = (shape.active, shape.rows.len()) else {
        return;
    };
    let to = if down {
        (active + 1) % len
    } else {
        (active + len - 1) % len
    };
    let bar = bar(model);
    bar.highlight = to;
    bar.moved = true;
    model.dirty = true;
}

/// Esc: one step back. An empty line closes the bar; the window's own Esc must not also
/// leave the view.
fn back(model: &mut Model) {
    if bar(model).input.is_empty() {
        close(model);
    } else {
        change(model, "", 0);
    }
}

/// Nothing left after the verb: the tag turns back into its word, to be edited. True
/// when it did.
fn backspace(model: &mut Model) -> bool {
    let bar = bar(model);
    match tag_len(&bar.input) {
        Some(len) if bar.input.len() == len + 1 => {
            let word = bar.input[..len].to_string();
            change(model, &word, 0);
            true
        }
        _ => false,
    }
}

/// The field changed: the line is the tag's word and what the field holds.
fn edited(model: &mut Model) {
    let bar = bar(model);
    let value = bar.field.value().to_string();
    let at = bar.field.cursor();
    let from_end = value.chars().count().saturating_sub(at);
    let line = match tag_len(&bar.input) {
        Some(len) => format!("{} {value}", &bar.input[..len]),
        None => value,
    };
    change(model, &line, from_end);
}

/// The keys while the bar is open: it has the keyboard. Ctrl+Q is the frame's.
pub fn handle_key(model: &mut Model, key: &KeyEvent, event: &Event) {
    if actions::is(Action::ToggleCommandBar, key) {
        return close(model);
    }
    match key.code {
        KeyCode::Esc => back(model),
        // The TSX matches `e.key` whatever the modifiers.
        KeyCode::Up => move_by(model, false),
        KeyCode::Down => move_by(model, true),
        KeyCode::Enter => enter(model),
        KeyCode::Tab if key.modifiers == KeyModifiers::NONE => tab(model),
        KeyCode::Backspace if backspace(model) => {}
        _ => {
            let Some(request) = to_input_request(event) else {
                return;
            };
            let bar = bar(model);
            match bar.field.handle(request) {
                Some(changed) if changed.value => edited(model),
                Some(_) => model.dirty = true,
                None => {}
            }
        }
    }
}

/// A bracketed paste goes into the field on one line.
pub fn paste(model: &mut Model, text: &str) {
    let bar = bar(model);
    let mut changed = false;
    for ch in text.chars() {
        let ch = if ch == '\n' || ch == '\r' || ch == '\t' {
            ' '
        } else {
            ch
        };
        changed |= bar
            .field
            .handle(InputRequest::InsertChar(ch))
            .is_some_and(|c| c.value);
    }
    if changed {
        edited(model);
    }
}

/// A click on a row of the list accepts it.
pub fn click_row(model: &mut Model, index: usize) {
    let shape = shape(model);
    if let Some(row) = shape.rows.get(index).cloned() {
        bar(model).highlight = index;
        accept(model, row);
    }
}

/// What a verb is doing right now, for the right edge of its row. `on` is what earns the
/// signal colour.
fn live_state(model: &Model, verb: Verb) -> Option<(String, bool)> {
    let app = &model.app;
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
            let devices = model
                .devices
                .list
                .as_ref()
                .map_or(0, |list| list.devices.len());
            (plural(devices, "device"), false)
        }
        Verb::Trace => (plural(model.flows.trace_lines.len(), "line"), false),
        Verb::Store => (plural(model.store.entries.as_ref()?.len(), "key"), false),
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
            let follow = model.ui.follow;
            (if follow { "on" } else { "off" }.into(), follow)
        }
        _ => return None,
    })
}

// ------------------------------------------------------------------------- drawing

/// One line of the list as drawn: a rule between sections, a caption, a row (by its
/// place among the rows) or a line of the preview.
enum ListLine {
    Rule,
    Caption(String),
    Row(usize),
    Preview(Answer),
}

fn list_lines(shape: &Shape) -> Vec<ListLine> {
    let mut lines = Vec::new();
    let mut index = 0;
    for (at, section) in shape.sections.iter().enumerate() {
        if at > 0 {
            lines.push(ListLine::Rule);
        }
        if let Some(caption) = &section.caption {
            lines.push(ListLine::Caption(caption.clone()));
        }
        for _ in &section.rows {
            lines.push(ListLine::Row(index));
            index += 1;
        }
    }
    if !shape.preview.is_empty() {
        if !shape.sections.is_empty() {
            lines.push(ListLine::Rule);
        }
        lines.push(ListLine::Caption("THEN ANSWER WITH".into()));
        lines.extend(shape.preview.iter().map(|a| ListLine::Preview(*a)));
    }
    lines
}

/// Spans laid out in columns: each `(text, width, style)` clipped or padded to its width.
fn cells(parts: Vec<(String, usize, Style)>) -> Vec<Span<'static>> {
    parts
        .into_iter()
        .filter(|(_, w, _)| *w > 0)
        .map(|(text, w, style)| Span::styled(fit(&text, w), style))
        .collect()
}

/// `text` right-aligned in `w` columns.
fn right(text: &str, w: usize) -> String {
    let text = truncate(text, w);
    format!("{}{text}", " ".repeat(w.saturating_sub(width(&text))))
}

fn row_line(model: &Model, row: &Row, active: bool, w: usize, theme: &Theme) -> Line<'static> {
    let muted = theme.muted_text();
    let faint = theme.dim_text();
    let gap = || (" ".to_string(), 1usize, Style::new());
    let spans = match row {
        Row::Flow {
            name, does, keys, ..
        } => {
            let keys = kbd(keys);
            let kw = width(&keys);
            let nw = 10.min(w);
            let dw = w.saturating_sub(nw + kw + 2);
            cells(vec![
                (
                    name.to_string(),
                    nw,
                    theme.signal_text().add_modifier(Modifier::BOLD),
                ),
                (does.clone(), dw, theme.text()),
                gap(),
                gap(),
                (keys, kw.min(w.saturating_sub(nw + dw + 2)), faint),
            ])
        }
        Row::Verb(info) => {
            let state = live_state(model, info.verb);
            let nw = 10.min(w);
            let sw = 11.min(w.saturating_sub(nw));
            let rest = w.saturating_sub(nw + sw + 2);
            let syntax = rest * 11 / 21;
            let does = rest - syntax;
            let (text, on) = state.unwrap_or_default();
            cells(vec![
                (
                    info.verb.name().to_string(),
                    nw,
                    theme.text().add_modifier(Modifier::BOLD),
                ),
                (info.syntax.to_string(), syntax, muted),
                gap(),
                (info.does.to_string(), does, muted),
                gap(),
                (
                    right(&text, sw.saturating_sub(1)),
                    sw.saturating_sub(1),
                    if on { theme.signal_text() } else { faint },
                ),
            ])
        }
        Row::Enter { text, .. } => {
            let lw = 6.min(w);
            cells(vec![
                ("enter".into(), lw, faint),
                (text.clone(), w.saturating_sub(lw), theme.text()),
            ])
        }
        Row::Url(suggestion) => {
            let count = if suggestion.below {
                format!("everything below, {}", plural(suggestion.count, "flow"))
            } else {
                plural(suggestion.count, "flow")
            };
            let mw = 7.min(w);
            let cw = width(&count).min(w.saturating_sub(mw));
            // Keeps its place on every row, so the counts stay in one column.
            let tw = 4.min(w.saturating_sub(mw + cw));
            let lw = w.saturating_sub(mw + cw + tw + 1);
            let mut spans = cells(vec![(suggestion.method.clone(), mw, muted)]);
            spans.extend(label_spans(suggestion, lw, theme));
            spans.extend(cells(vec![
                gap(),
                (count, cw, muted),
                (
                    if active { " tab".into() } else { String::new() },
                    tw,
                    faint,
                ),
            ]));
            spans
        }
        Row::Key(suggestion) => {
            // The key over 1 of the row and its value over 1.2, as the app's `fr`s; the
            // tab hint keeps its place.
            let tw = 4.min(w);
            let rest = w.saturating_sub(tw + 1);
            let kw = rest * 10 / 22;
            let vw = rest - kw;
            let mut spans = key_spans(suggestion, kw, theme);
            spans.extend(cells(vec![
                gap(),
                (suggestion.value.clone(), vw, faint),
                (
                    if active { " tab".into() } else { String::new() },
                    tw,
                    faint,
                ),
            ]));
            spans
        }
        Row::Choice(word) => cells(vec![(word.clone(), w, theme.text())]),
        Row::Answer(answer) => answer_cells(*answer, w, theme.text(), theme),
    };
    let line = Line::from(spans);
    if active {
        line.style(theme.selected_row())
    } else {
        line
    }
}

/// A suggested key in `w` columns, muted, with what was typed in the text colour and bold.
fn key_spans(suggestion: &KeySuggestion, w: usize, theme: &Theme) -> Vec<Span<'static>> {
    let key = truncate(&suggestion.key, w);
    let pad = " ".repeat(w.saturating_sub(width(&key)));
    let muted = theme.muted_text();
    let marked = suggestion
        .typed
        .filter(|(from, to)| from < to && key.is_char_boundary(*from) && key.is_char_boundary(*to));
    let mut spans = match marked {
        // Only where the clipped key still holds the whole of what was typed.
        Some((from, to)) if !key[..to].ends_with('…') => vec![
            Span::styled(key[..from].to_string(), muted),
            Span::styled(
                key[from..to].to_string(),
                theme.text().add_modifier(Modifier::BOLD),
            ),
            Span::styled(key[to..].to_string(), muted),
        ],
        _ => vec![Span::styled(key, muted)],
    };
    spans.push(Span::raw(pad));
    spans
}

fn answer_cells(answer: Answer, w: usize, style: Style, theme: &Theme) -> Vec<Span<'static>> {
    let aw = 6.min(w);
    cells(vec![
        ("→".into(), aw, theme.dim_text()),
        (answer.label().to_string(), w.saturating_sub(aw), style),
    ])
}

/// A suggestion's label in `w` columns, with what was typed in the text colour and bold.
fn label_spans(suggestion: &UrlSuggestion, w: usize, theme: &Theme) -> Vec<Span<'static>> {
    let label = truncate(&suggestion.label, w);
    let pad = " ".repeat(w.saturating_sub(width(&label)));
    let muted = theme.muted_text();
    let mut spans = Vec::new();
    match suggestion.typed {
        Some((from, to))
            if from < to && label.is_char_boundary(from) && label.is_char_boundary(to) =>
        {
            spans.push(Span::styled(label[..from].to_string(), muted));
            spans.push(Span::styled(
                label[from..to].to_string(),
                theme.text().add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(label[to..].to_string(), muted));
        }
        _ => spans.push(Span::styled(label, muted)),
    }
    spans.push(Span::raw(pad));
    spans
}

/// The verb's grammar under the field: each slot in brackets, the one being typed in the
/// signal colour, and the step's question on the right.
fn grammar_line(parsed: &Parsed, w: usize, theme: &Theme) -> Line<'static> {
    let faint = theme.dim_text();
    let current = parsed.current;
    let mut spans = vec![Span::styled(
        parsed.verb.map_or("", Verb::name).to_string(),
        faint,
    )];
    for (index, slot) in parsed.slots.iter().enumerate() {
        let now = current == Some(index);
        if slot.arrow {
            spans.push(Span::styled(" →", faint));
        }
        let edge = if now {
            Style::new().fg(theme.signal)
        } else {
            Style::new().fg(theme.strong)
        };
        let label = if now { theme.signal_text() } else { faint };
        spans.push(Span::raw(" "));
        spans.push(Span::styled("[", edge));
        spans.push(Span::styled(slot.label.clone(), label));
        spans.push(Span::styled("]", edge));
    }
    let used: usize = spans.iter().map(|s| width(&s.content)).sum();
    if let Some(slot) = current.and_then(|at| parsed.slots.get(at)) {
        let step = format!(
            "Step {} of {}: {}",
            current.unwrap_or(0) + 1,
            parsed.slots.len(),
            slot.question
        );
        let room = w.saturating_sub(used + 2);
        if room > 0 {
            spans.push(Span::styled(format!("  {}", right(&step, room)), faint));
        }
    }
    clip(spans, w)
}

/// A line of spans cut at `w` columns.
fn clip(spans: Vec<Span<'static>>, w: usize) -> Line<'static> {
    let mut out = Vec::new();
    let mut used = 0;
    for span in spans {
        let sw = width(&span.content);
        if used + sw <= w {
            used += sw;
            out.push(span);
        } else {
            let room = w.saturating_sub(used);
            if room > 0 {
                out.push(Span::styled(truncate(&span.content, room), span.style));
            }
            break;
        }
    }
    Line::from(out)
}

fn footer_line(shape: &Shape, w: usize, theme: &Theme) -> Line<'static> {
    let faint = theme.dim_text();
    let mut parts: Vec<&str> = Vec::new();
    let mut end: Option<(String, Style)> = None;
    if shape.tagged {
        let fills_in = shape
            .rows
            .iter()
            .any(|row| matches!(row, Row::Url(_) | Row::Choice(_)));
        if fills_in {
            parts.push("tab accept");
        }
        if shape.next.is_some() {
            parts.push("enter next step");
        } else if shape.parsed.command.is_some() || !shape.rows.is_empty() {
            parts.push("enter run");
        }
        if let Some(problem) = &shape.parsed.problem {
            end = Some((problem.clone(), theme.err_text()));
        } else if let Some(matching) = &shape.matching {
            end = Some((matching.clone(), theme.signal_text()));
        }
    } else {
        parts.extend(["up down move", "tab complete", "enter run"]);
        end = Some((
            "a number jumps to that flow, anything else searches".into(),
            faint,
        ));
    }
    let left = parts.join("   ");
    let lw = width(&left).min(w);
    let mut spans = vec![Span::styled(truncate(&left, lw), faint)];
    if let Some((text, style)) = end {
        let room = w.saturating_sub(lw + 3);
        if room > 0 {
            spans.push(Span::styled(format!("   {}", right(&text, room)), style));
        }
    }
    clip(spans, w)
}

/// The panel's place: under the top bar, centred, 96 columns at most.
fn panel_rect(area: Rect, height: u16) -> Rect {
    let w = area.width.saturating_sub(4).min(96);
    let h = height.min(area.height.saturating_sub(2));
    Rect::new(area.x + (area.width - w) / 2, area.y + 1, w, h)
}

pub fn draw(f: &mut Frame, area: Rect, model: &mut Model, theme: &Theme) {
    if area.width < 20 || area.height < 6 {
        return;
    }
    let shape = shape(model);
    let lines = list_lines(&shape);
    let grammar = shape.tagged && !shape.parsed.slots.is_empty();
    // Field, rule, [grammar, rule], list, [rule], footer, and the border.
    let chrome = 2 + 2 + if grammar { 2 } else { 0 } + u16::from(!lines.is_empty()) + 1;
    let wanted = chrome + lines.len() as u16;
    let rect = panel_rect(area, wanted);
    let list_room = rect.height.saturating_sub(chrome) as usize;

    // Keep the highlighted row in view.
    let active_line = shape.active.and_then(|a| {
        lines
            .iter()
            .position(|l| matches!(l, ListLine::Row(i) if *i == a))
    });
    let total = model.flows.order.len();
    let bar = bar(model);
    if let Some(at) = active_line {
        // A section's caption comes into view with its first row.
        let top = if at > 0 && matches!(lines[at - 1], ListLine::Caption(_)) {
            at - 1
        } else {
            at
        };
        if top < bar.scroll {
            bar.scroll = top;
        } else if at >= bar.scroll + list_room {
            bar.scroll = at + 1 - list_room;
        }
    }
    bar.scroll = bar.scroll.min(lines.len().saturating_sub(list_room));
    let scroll = bar.scroll;
    let field = bar.field.clone();

    f.render_widget(Clear, rect);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme.signal).bg(theme.menu))
        .style(theme.menu_style());
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    model.frame.hit.push(rect, Target::CommandBar);
    if inner.width < 4 || inner.height < 3 {
        return;
    }
    let w = inner.width.saturating_sub(2) as usize;
    let row_rect = |y: u16| Rect::new(inner.x + 1, y, inner.width.saturating_sub(2), 1);
    let rule_line = || Line::styled("─".repeat(inner.width as usize), theme.border());
    let mut y = inner.y;
    let bottom = inner.y + inner.height;

    // The field: `>`, the tag, the text or the placeholder, and `esc` on the right.
    let mut spans = vec![Span::styled(
        "> ",
        theme.signal_text().add_modifier(Modifier::BOLD),
    )];
    let mut x = 2usize;
    if let Some(verb) = shape.parsed.verb.filter(|_| shape.tagged) {
        spans.push(tag(verb.name(), theme));
        spans.push(Span::raw(" "));
        x += tag_width(verb.name()) as usize + 1;
    }
    let room = w.saturating_sub(x + 4);
    let cursor = if field.value().is_empty() && !shape.tagged {
        let placeholder = format!("Type a verb, or search {}", plural(total, "flow"));
        spans.push(Span::styled(fit(&placeholder, room), theme.dim_text()));
        x
    } else {
        let scroll_by = field.visual_scroll(room.saturating_sub(1));
        let shown: String = skip_columns(field.value(), scroll_by);
        spans.push(Span::styled(fit(&shown, room), theme.text()));
        x + field.visual_cursor().saturating_sub(scroll_by)
    };
    spans.push(Span::styled(
        right("esc", w.saturating_sub(x + room)),
        theme.dim_text(),
    ));
    f.render_widget(Paragraph::new(Line::from(spans)), row_rect(y));
    if model.focus == Focus::CommandBar {
        f.set_cursor_position(Position::new(inner.x + 1 + cursor as u16, y));
    }
    y += 1;
    let rule = |f: &mut Frame, y: u16| {
        f.render_widget(
            Paragraph::new(rule_line()),
            Rect::new(inner.x, y, inner.width, 1),
        )
    };
    if y < bottom {
        rule(f, y);
        y += 1;
    }
    if grammar && y + 1 < bottom {
        f.render_widget(
            Paragraph::new(grammar_line(&shape.parsed, w, theme)),
            row_rect(y),
        );
        rule(f, y + 1);
        y += 2;
    }

    // The list, windowed.
    for line in lines.iter().skip(scroll).take(list_room) {
        if y >= bottom {
            break;
        }
        match line {
            ListLine::Rule => rule(f, y),
            ListLine::Caption(caption) => f.render_widget(
                Paragraph::new(Line::styled(truncate(caption, w), theme.dim_text())),
                row_rect(y),
            ),
            ListLine::Row(index) => {
                let active = shape.active == Some(*index);
                let full = Rect::new(inner.x, y, inner.width, 1);
                if active {
                    f.render_widget(Block::new().style(theme.selected_row()), full);
                }
                let row = &shape.rows[*index];
                f.render_widget(
                    Paragraph::new(row_line(model, row, active, w, theme)),
                    row_rect(y),
                );
                model.frame.hit.push(full, Target::CommandRow(*index));
            }
            ListLine::Preview(answer) => f.render_widget(
                Paragraph::new(Line::from(answer_cells(
                    *answer,
                    w,
                    theme.muted_text(),
                    theme,
                ))),
                row_rect(y),
            ),
        }
        y += 1;
    }

    if !lines.is_empty() && y + 1 < bottom {
        rule(f, y);
        y += 1;
    }
    let footer_y = bottom
        .saturating_sub(1)
        .max(y.min(bottom.saturating_sub(1)));
    f.render_widget(
        Paragraph::new(footer_line(&shape, w, theme)),
        row_rect(footer_y),
    );
}

/// `text` without its first `columns` display columns.
fn skip_columns(text: &str, columns: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for ch in text.chars() {
        if used < columns {
            used += width(ch.encode_utf8(&mut [0; 4]));
            continue;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests;
