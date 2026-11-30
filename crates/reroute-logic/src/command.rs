//! The command bar's language: what a line of input means. Ported from
//! src/lib/command.ts (and its tests, src/lib/command.test.ts). Pure: no store, no UI.
//! Running a command is `commands.rs`.
//!
//! Offsets and lengths are bytes, not UTF-16 units; nothing outside this file relies on
//! them. `Parsed::current` is an `Option<usize>` where the TypeScript used `-1`.

use crate::theme::ThemeChoice;
use crate::theme::{parse_theme_choice, theme_choices};

/// The words the `theme` verb accepts: the ids of `THEME_CHOICES` in src/lib/theme.ts,
/// in its order.
fn theme_words() -> Vec<&'static str> {
    theme_choices().into_iter().map(ThemeChoice::key).collect()
}

/// `OS` of src/lib/platform.ts.
#[allow(dead_code)]
const OS: &str = if cfg!(windows) { "Windows" } else { "macOS" };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Capture,
    Find,
    Mock,
    Redirect,
    Script,
    Store,
    Expose,
    Pair,
    Diff,
    Trace,
    Connect,
    Skip,
    Delegate,
    Settings,
    Theme,
    Layout,
    Sources,
    Follow,
    Update,
}

impl Verb {
    /// The word typed for the verb.
    pub fn name(self) -> &'static str {
        match self {
            Verb::Capture => "capture",
            Verb::Find => "find",
            Verb::Mock => "mock",
            Verb::Redirect => "redirect",
            Verb::Script => "script",
            Verb::Store => "store",
            Verb::Expose => "expose",
            Verb::Pair => "pair",
            Verb::Diff => "diff",
            Verb::Trace => "trace",
            Verb::Connect => "connect",
            Verb::Skip => "skip",
            Verb::Delegate => "delegate",
            Verb::Settings => "settings",
            Verb::Theme => "theme",
            Verb::Layout => "layout",
            Verb::Sources => "sources",
            Verb::Follow => "follow",
            Verb::Update => "update",
        }
    }

    /// The verb a typed word names (exactly, already lower-cased), or None.
    pub fn from_word(word: &str) -> Option<Verb> {
        VERBS.iter().map(|v| v.verb).find(|v| v.name() == word)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerbInfo {
    pub verb: Verb,
    /// As listed in the command bar: `mock <url> → <file | folder>`.
    pub syntax: &'static str,
    /// A few words on what it does: "Answer from a local file".
    pub does: &'static str,
}

const fn info(verb: Verb, syntax: &'static str, does: &'static str) -> VerbInfo {
    VerbInfo { verb, syntax, does }
}

/// Every verb, in the order the command bar lists them.
pub const VERBS: [VerbInfo; 19] = [
    info(
        Verb::Capture,
        "capture pause | resume | clear",
        "Record traffic",
    ),
    info(Verb::Find, "find <text>", "Search every header and body"),
    info(
        Verb::Mock,
        "mock <url> → <file | folder>",
        "Answer from a local file",
    ),
    info(
        Verb::Redirect,
        "redirect <url> → <host>",
        "Send to another server",
    ),
    info(Verb::Script, "script <url>", "Change it with JavaScript"),
    info(
        Verb::Store,
        "store [key | clear]",
        "What scripts keep between runs",
    ),
    info(
        Verb::Expose,
        "expose <port> → <host | any>",
        "Open a local port onto a host",
    ),
    info(Verb::Pair, "pair [port]", "Show the QR code for a phone"),
    info(Verb::Diff, "diff <#a> <#b>", "Compare two JSON bodies"),
    info(Verb::Trace, "trace [text]", "App log lines between calls"),
    info(
        Verb::Connect,
        if cfg!(windows) {
            "connect pc | android | ios | agents"
        } else {
            "connect mac | android | ios | agents"
        },
        "Certificate and device setup",
    ),
    info(Verb::Skip, "skip <host>", "Leave a host encrypted"),
    info(Verb::Delegate, "delegate on | off", "Let AI agents connect"),
    info(Verb::Settings, "settings", "Open the settings"),
    info(
        Verb::Theme,
        "theme dark | light | system",
        if cfg!(windows) {
            "Dark, light, or as Windows has it"
        } else {
            "Dark, light, or as macOS has it"
        },
    ),
    info(
        Verb::Layout,
        "layout right | bottom | hidden",
        "Where the inspector sits",
    ),
    info(Verb::Sources, "sources", "Show or hide the sources column"),
    info(
        Verb::Follow,
        "follow on | off",
        "Keep the newest flow selected",
    ),
    info(Verb::Update, "update", "Check for a new version now"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureAction {
    Show,
    Pause,
    Resume,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Mac,
    Android,
    Ios,
    Agents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutChoice {
    Right,
    Bottom,
    Hidden,
}

/// What Enter runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `capture` alone goes to the capture view.
    Capture {
        action: CaptureAction,
    },
    /// `find <text>`, and any input that is neither a verb nor a number. `find` alone has empty text.
    Find {
        text: String,
    },
    /// A bare number: go to that flow in capture.
    Jump {
        id: u64,
    },
    /// No url: open Mocks. A url alone: mock it from the last captured answer. With a path:
    /// answer from that file or folder.
    Mock {
        url: Option<String>,
        path: Option<String>,
    },
    /// No url: open Redirects. `to` is what was typed after the arrow: `host`, `host:port` or a whole URL.
    Redirect {
        url: Option<String>,
        to: Option<String>,
    },
    /// No url: open Scripting.
    Script {
        url: Option<String>,
    },
    /// The script store on the Scripting screen. With a key: that key, selected.
    Store {
        key: Option<String>,
    },
    /// `store clear`: empties the script store.
    ClearStore,
    /// No port: open Exposed ports. `host` None means any host (`expose 8888 → any`).
    Expose {
        port: Option<u16>,
        host: Option<String>,
        host_port: Option<u16>,
    },
    Pair {
        port: Option<u16>,
    },
    /// Both None: open Diff as it is (or with the two selected flows).
    Diff {
        a: Option<u64>,
        b: Option<u64>,
    },
    Trace {
        text: String,
    },
    Connect {
        card: Option<Card>,
    },
    /// No host: open the Skip setting.
    Skip {
        host: Option<String>,
    },
    Delegate {
        on: bool,
    },
    Settings,
    Theme {
        theme: ThemeChoice,
    },
    Layout {
        layout: LayoutChoice,
    },
    /// Shows or hides the sources column.
    Sources,
    Follow {
        on: bool,
    },
    Update,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    /// A URL pattern: suggested from captured flows.
    Url,
    /// A file or a folder on this Mac.
    Path,
    /// Where a redirect sends to: host, host:port or a URL.
    Target,
    Port,
    Host,
    /// A flow by its number, with or without `#`.
    Flow,
    Text,
    /// One of a few fixed words (`choices`).
    Choice,
    /// A key of the script store: suggested from the store.
    Key,
}

/// One place of a verb's grammar, with what has been typed into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// As drawn in the grammar line under the field: `url`, `file | folder`, `host | any`, `on | off`.
    pub label: String,
    pub kind: SlotKind,
    /// What has been typed into it, trimmed; empty when nothing yet.
    pub value: String,
    /// The fixed words it accepts: all of a `choice` slot, or the one word another slot also takes (`any`).
    pub choices: Vec<String>,
    pub optional: bool,
    /// An arrow stands before this slot in the grammar.
    pub arrow: bool,
    /// What this step asks, for the hint "Step 1 of 2: which requests?".
    pub question: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    /// The input as the field should show it: arrows typed as `->`, `>` or ` to ` become `→`.
    pub text: String,
    /// The verb, once its word is complete: typed in full and followed by a space, or the whole input.
    pub verb: Option<Verb>,
    /// `text` after the verb and its space; all of `text` while there is no verb.
    pub rest: String,
    /// The verb's grammar; empty without a verb or for a verb that takes nothing.
    pub slots: Vec<Slot>,
    /// Index in `slots` of the one being typed (where the input ends), or None (-1 in the TS).
    pub current: Option<usize>,
    /// What Enter runs, or None while the input is not a whole command.
    pub command: Option<Command>,
    /// Why it is not one, when something typed is wrong ("A port is a number from 1 to 65535").
    pub problem: Option<String>,
}

// ---- Grammar ----

struct SlotSpec {
    label: String,
    kind: SlotKind,
    choices: Vec<&'static str>,
    optional: bool,
    arrow: bool,
    question: &'static str,
}

const CAPTURE_ACTIONS: [&str; 3] = ["pause", "resume", "clear"];
const CARDS: [&str; 4] = ["mac", "android", "ios", "agents"];
const ON_OFF: [&str; 2] = ["on", "off"];
const LAYOUTS: [&str; 3] = ["right", "bottom", "hidden"];
/// The word after `store` that empties it rather than naming a key.
const STORE_CLEAR: &str = "clear";

fn spec(label: &str, kind: SlotKind, question: &'static str) -> SlotSpec {
    SlotSpec {
        label: label.to_string(),
        kind,
        choices: Vec::new(),
        optional: false,
        arrow: false,
        question,
    }
}

fn choice_slot(choices: &[&'static str], question: &'static str, optional: bool) -> SlotSpec {
    SlotSpec {
        label: choices.join(" | "),
        kind: SlotKind::Choice,
        choices: choices.to_vec(),
        optional,
        arrow: false,
        question,
    }
}

fn grammar(verb: Verb) -> Vec<SlotSpec> {
    let arrow = |mut s: SlotSpec| {
        s.arrow = true;
        s
    };
    let optional = |mut s: SlotSpec| {
        s.optional = true;
        s
    };
    match verb {
        Verb::Capture => vec![choice_slot(&CAPTURE_ACTIONS, "what to do?", true)],
        Verb::Find => vec![spec("text", SlotKind::Text, "find what?")],
        Verb::Mock => vec![
            spec("url", SlotKind::Url, "which requests?"),
            arrow(spec("file | folder", SlotKind::Path, "answer with what?")),
        ],
        Verb::Redirect => vec![
            spec("url", SlotKind::Url, "which requests?"),
            arrow(spec("host", SlotKind::Target, "send them where?")),
        ],
        Verb::Script => vec![spec("url", SlotKind::Url, "which requests?")],
        Verb::Store => {
            let mut key = optional(spec("key | clear", SlotKind::Key, "which key?"));
            key.choices = vec![STORE_CLEAR];
            vec![key]
        }
        Verb::Expose => {
            let mut host = arrow(spec("host | any", SlotKind::Host, "reach which host?"));
            host.choices = vec!["any"];
            vec![spec("port", SlotKind::Port, "which local port?"), host]
        }
        Verb::Pair => vec![optional(spec("port", SlotKind::Port, "which port?"))],
        Verb::Diff => vec![
            spec("#a", SlotKind::Flow, "which flow first?"),
            spec("#b", SlotKind::Flow, "compared with which?"),
        ],
        Verb::Trace => vec![optional(spec("text", SlotKind::Text, "which lines?"))],
        Verb::Connect => vec![choice_slot(&CARDS, "which device?", true)],
        Verb::Skip => vec![optional(spec("host", SlotKind::Host, "which host?"))],
        Verb::Delegate => vec![choice_slot(&ON_OFF, "let agents connect?", false)],
        Verb::Settings | Verb::Sources | Verb::Update => vec![],
        Verb::Theme => vec![choice_slot(&theme_words(), "which theme?", false)],
        Verb::Layout => vec![choice_slot(&LAYOUTS, "where to?", false)],
        Verb::Follow => vec![choice_slot(&ON_OFF, "keep following?", false)],
    }
}

// Only these verbs have an arrow in their grammar, so only there is `->`, `>` or ` to ` an arrow.
fn has_arrow(verb: Verb) -> bool {
    matches!(verb, Verb::Mock | Verb::Redirect | Verb::Expose)
}

const PORT_PROBLEM: &str = "A port is a number from 1 to 65535";
const FLOW_PROBLEM: &str = "A flow is a positive number, like 238 or #238";

fn as_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 6 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = text.parse().ok()?;
    if (1..=65535).contains(&n) {
        Some(n as u16)
    } else {
        None
    }
}

/// `Number.isSafeInteger` bound.
const MAX_SAFE: u64 = 9_007_199_254_740_991;

fn as_flow(text: &str) -> Option<u64> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok()?;
    if n > 0 && n <= MAX_SAFE {
        Some(n)
    } else {
        None
    }
}

fn choice_problem(verb: Verb, choices: &[&str]) -> String {
    let list = if choices.len() > 1 {
        format!(
            "{} or {}",
            choices[..choices.len() - 1].join(", "),
            choices[choices.len() - 1]
        )
    } else {
        choices[0].to_string()
    };
    format!("{} takes {}", verb.name(), list)
}

/// The first arrow in `rest`, as the regex `\s*(?:->|>)\s*|\s+to\s+` finds it: byte start
/// and end of the match.
fn find_arrow(rest: &str) -> Option<(usize, usize)> {
    let chars: Vec<(usize, char)> = rest.char_indices().collect();
    let byte_at = |i: usize| chars.get(i).map_or(rest.len(), |c| c.0);
    let ws_end = |mut i: usize| {
        while i < chars.len() && chars[i].1.is_whitespace() {
            i += 1;
        }
        i
    };
    let mut i = 0;
    while i < chars.len() {
        let j = ws_end(i);
        // `->` or `>` after the (possibly empty) whitespace.
        let arrow_len = if rest[byte_at(j)..].starts_with("->") {
            Some(2)
        } else if rest[byte_at(j)..].starts_with('>') {
            Some(1)
        } else {
            None
        };
        if let Some(len) = arrow_len {
            return Some((byte_at(i), byte_at(ws_end(j + len))));
        }
        // ` to `: whitespace, `to`, whitespace.
        if j > i && rest[byte_at(j)..].starts_with("to") {
            let k = ws_end(j + 2);
            if k > j + 2 {
                return Some((byte_at(i), byte_at(k)));
            }
        }
        // A whitespace run that failed here fails from every later start inside it.
        i = if j > i { j } else { i + 1 };
    }
    None
}

// The first arrow typed in a verb's rest, as the field should show it: one space on each side,
// and a trailing space kept so that typing can go on. Input that already has `→` is left alone.
fn normalize_arrow(rest: &str) -> String {
    if rest.contains('→') {
        return rest.to_string();
    }
    let Some((start, end)) = find_arrow(rest) else {
        return rest.to_string();
    };
    let before = rest[..start].trim_end();
    let after = &rest[end..];
    if before.is_empty() {
        format!("→ {after}")
    } else {
        format!("{before} → {after}")
    }
}

struct Meaning {
    command: Option<Command>,
    problem: Option<String>,
}

fn whole(command: Command) -> Meaning {
    Meaning {
        command: Some(command),
        problem: None,
    }
}
fn not_yet() -> Meaning {
    Meaning {
        command: None,
        problem: None,
    }
}
fn wrong(problem: impl Into<String>) -> Meaning {
    Meaning {
        command: None,
        problem: Some(problem.into()),
    }
}

fn non_empty(s: &str) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

fn has_space(s: &str) -> bool {
    s.chars().any(char::is_whitespace)
}

fn interpret(verb: Verb, values: &[String], has_arrow: bool, extra: bool) -> Meaning {
    let v0 = values.first().map_or("", String::as_str);
    let v1 = values.get(1).map_or("", String::as_str);
    match verb {
        Verb::Capture => {
            if v0.is_empty() {
                return whole(Command::Capture {
                    action: CaptureAction::Show,
                });
            }
            match v0.to_lowercase().as_str() {
                "pause" => whole(Command::Capture {
                    action: CaptureAction::Pause,
                }),
                "resume" => whole(Command::Capture {
                    action: CaptureAction::Resume,
                }),
                "clear" => whole(Command::Capture {
                    action: CaptureAction::Clear,
                }),
                _ => wrong(choice_problem(verb, &CAPTURE_ACTIONS)),
            }
        }
        Verb::Find => whole(Command::Find {
            text: v0.to_string(),
        }),
        Verb::Mock => {
            if !has_arrow {
                return whole(Command::Mock {
                    url: non_empty(v0),
                    path: None,
                });
            }
            if !v0.is_empty() && !v1.is_empty() {
                whole(Command::Mock {
                    url: non_empty(v0),
                    path: non_empty(v1),
                })
            } else {
                not_yet()
            }
        }
        Verb::Redirect => {
            if !has_arrow {
                return if v0.is_empty() {
                    whole(Command::Redirect {
                        url: None,
                        to: None,
                    })
                } else {
                    not_yet()
                };
            }
            if !v0.is_empty() && !v1.is_empty() {
                whole(Command::Redirect {
                    url: non_empty(v0),
                    to: non_empty(v1),
                })
            } else {
                not_yet()
            }
        }
        Verb::Script => whole(Command::Script { url: non_empty(v0) }),
        // A key may hold spaces: it is all of the rest. `clear` is the fixed word, in any
        // case, as the other verbs take theirs.
        Verb::Store => {
            if v0.eq_ignore_ascii_case(STORE_CLEAR) {
                whole(Command::ClearStore)
            } else {
                whole(Command::Store { key: non_empty(v0) })
            }
        }
        Verb::Expose => {
            if v0.is_empty() && !has_arrow && v1.is_empty() {
                return whole(Command::Expose {
                    port: None,
                    host: None,
                    host_port: None,
                });
            }
            let port = if v0.is_empty() { None } else { as_port(v0) };
            if !v0.is_empty() && port.is_none() {
                return wrong(PORT_PROBLEM);
            }
            let (true, false, Some(port)) = (has_arrow, v1.is_empty(), port) else {
                return not_yet();
            };
            if v1.to_lowercase() == "any" {
                return whole(Command::Expose {
                    port: Some(port),
                    host: None,
                    host_port: None,
                });
            }
            if has_space(v1) {
                return wrong("A host has no spaces");
            }
            if let Some(colon) = v1.rfind(':') {
                let tail = &v1[colon + 1..];
                if colon > 0 && !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
                    let Some(host_port) = as_port(tail) else {
                        return wrong(PORT_PROBLEM);
                    };
                    return whole(Command::Expose {
                        port: Some(port),
                        host: Some(v1[..colon].to_string()),
                        host_port: Some(host_port),
                    });
                }
            }
            whole(Command::Expose {
                port: Some(port),
                host: Some(v1.to_string()),
                host_port: None,
            })
        }
        Verb::Pair => {
            if v0.is_empty() {
                return whole(Command::Pair { port: None });
            }
            match as_port(v0) {
                None => wrong(PORT_PROBLEM),
                port => whole(Command::Pair { port }),
            }
        }
        Verb::Diff => {
            let a = if v0.is_empty() { None } else { as_flow(v0) };
            let b = if v1.is_empty() { None } else { as_flow(v1) };
            if (!v0.is_empty() && a.is_none()) || (!v1.is_empty() && b.is_none()) {
                return wrong(FLOW_PROBLEM);
            }
            if extra {
                return wrong("diff compares two flows");
            }
            if v0.is_empty() {
                return whole(Command::Diff { a: None, b: None });
            }
            if v1.is_empty() {
                not_yet()
            } else {
                whole(Command::Diff { a, b })
            }
        }
        Verb::Trace => whole(Command::Trace {
            text: v0.to_string(),
        }),
        Verb::Connect => {
            if v0.is_empty() {
                return whole(Command::Connect { card: None });
            }
            // The first card is this machine: "mac" on a Mac, and "pc" is taken as the same card.
            let lower = v0.to_lowercase();
            let card = match if lower == "pc" { "mac" } else { lower.as_str() } {
                "mac" => Some(Card::Mac),
                "android" => Some(Card::Android),
                "ios" => Some(Card::Ios),
                "agents" => Some(Card::Agents),
                _ => None,
            };
            match card {
                Some(card) => whole(Command::Connect { card: Some(card) }),
                None => wrong(choice_problem(verb, &CARDS)),
            }
        }
        Verb::Skip => {
            if has_space(v0) {
                return wrong("A host has no spaces");
            }
            whole(Command::Skip {
                host: non_empty(v0),
            })
        }
        Verb::Delegate | Verb::Follow => {
            if v0.is_empty() {
                return not_yet();
            }
            let on = match v0.to_lowercase().as_str() {
                "on" => true,
                "off" => false,
                _ => return wrong(choice_problem(verb, &ON_OFF)),
            };
            whole(if verb == Verb::Delegate {
                Command::Delegate { on }
            } else {
                Command::Follow { on }
            })
        }
        Verb::Theme => {
            if v0.is_empty() {
                return not_yet();
            }
            let lower = v0.to_lowercase();
            match parse_theme_choice(Some(&lower)) {
                Some(theme) => whole(Command::Theme { theme }),
                None => wrong(choice_problem(verb, &theme_words())),
            }
        }
        Verb::Layout => {
            if v0.is_empty() {
                return not_yet();
            }
            match v0.to_lowercase().as_str() {
                "right" => whole(Command::Layout {
                    layout: LayoutChoice::Right,
                }),
                "bottom" => whole(Command::Layout {
                    layout: LayoutChoice::Bottom,
                }),
                "hidden" => whole(Command::Layout {
                    layout: LayoutChoice::Hidden,
                }),
                _ => wrong(choice_problem(verb, &LAYOUTS)),
            }
        }
        Verb::Settings | Verb::Sources | Verb::Update => {
            if extra {
                return wrong(format!("{} takes nothing more", verb.name()));
            }
            whole(match verb {
                Verb::Settings => Command::Settings,
                Verb::Sources => Command::Sources,
                _ => Command::Update,
            })
        }
    }
}

/// Reads a line of input. Never panics.
pub fn parse_command(input: &str) -> Parsed {
    let s = input.trim_start();
    let word_len = s.find(char::is_whitespace).unwrap_or(s.len());
    let word = &s[..word_len];
    let Some(verb) = Verb::from_word(&word.to_lowercase()) else {
        // Not a verb (or not typed in full yet): whatever it is, it searches, unless it is a number.
        let trimmed = s.trim();
        let command = if trimmed.is_empty() {
            None
        } else {
            Some(match as_flow(trimmed) {
                Some(id) => Command::Jump { id },
                None => Command::Find {
                    text: trimmed.to_string(),
                },
            })
        };
        return Parsed {
            text: s.to_string(),
            verb: None,
            rest: s.to_string(),
            slots: vec![],
            current: None,
            command,
            problem: None,
        };
    };

    let mut rest = s[word_len..].trim_start().to_string();
    let arrows = has_arrow(verb);
    if arrows {
        rest = normalize_arrow(&rest);
    }
    // Keep the whitespace typed after a bare verb, so that `mock ` stays `mock `.
    let text = if rest.is_empty() {
        s.to_string()
    } else {
        format!("{word} {rest}")
    };

    let specs = grammar(verb);
    let mut values: Vec<String> = vec![];
    let mut arrow_typed = false;
    let mut extra = false;
    let mut current = if specs.is_empty() { None } else { Some(0) };

    if arrows {
        if let Some(at) = rest.find('→') {
            arrow_typed = true;
            values = vec![
                rest[..at].trim().to_string(),
                rest[at + '→'.len_utf8()..].trim().to_string(),
            ];
            current = Some(1);
        } else {
            values = vec![rest.trim().to_string(), String::new()];
        }
    } else if verb == Verb::Diff {
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        values = vec![
            tokens.first().unwrap_or(&"").to_string(),
            tokens.get(1).unwrap_or(&"").to_string(),
        ];
        extra = tokens.len() > 2;
        // `^\S+\s`: the first word is finished by a space.
        if rest.find(char::is_whitespace).is_some_and(|i| i > 0) {
            current = Some(1);
        }
    } else if !specs.is_empty() {
        values = vec![rest.trim().to_string()];
    } else {
        extra = !rest.trim().is_empty();
    }

    let slots: Vec<Slot> = specs
        .into_iter()
        .enumerate()
        .map(|(i, spec)| Slot {
            label: spec.label,
            kind: spec.kind,
            value: values.get(i).cloned().unwrap_or_default(),
            choices: spec.choices.into_iter().map(String::from).collect(),
            optional: spec.optional,
            arrow: spec.arrow,
            question: spec.question,
        })
        .collect();

    let Meaning { command, problem } = interpret(verb, &values, arrow_typed, extra);
    Parsed {
        text,
        verb: Some(verb),
        rest,
        slots,
        current,
        command,
        problem,
    }
}

/// The verbs to list while no verb is complete: all of them for empty input, otherwise
/// those whose name starts with what has been typed (case-insensitive). Empty once a verb
/// is complete or when nothing starts that way.
pub fn matching_verbs(input: &str) -> Vec<VerbInfo> {
    let s = input.trim_start();
    if s.trim().is_empty() {
        return VERBS.to_vec();
    }
    if has_space(s) {
        return vec![];
    }
    let lower = s.to_lowercase();
    if Verb::from_word(&lower).is_some() {
        return vec![];
    }
    VERBS
        .iter()
        .filter(|v| v.verb.name().starts_with(&lower))
        .copied()
        .collect()
}

/// Tab: the input with the word being typed completed, followed by a space: the verb
/// (`mo` → `mock `; with several candidates, the first in `VERBS` order) or the word of a
/// `choice` slot (`theme d` → `theme dark`). None when there is nothing to complete.
pub fn complete_word(input: &str) -> Option<String> {
    let s = input.trim_start();
    if s.is_empty() {
        return None;
    }
    if !has_space(s) {
        let lower = s.to_lowercase();
        let hit = VERBS
            .iter()
            .find(|v| v.verb.name().starts_with(&lower) && v.verb.name().len() > lower.len());
        return hit.map(|v| format!("{} ", v.verb.name()));
    }
    // A choice word ends the input, so it takes no trailing space.
    let p = parse_command(s);
    let verb = p.verb?;
    let current = p.current?;
    if p.text.chars().next_back().is_some_and(char::is_whitespace) {
        return None;
    }
    let slot = p.slots.get(current)?;
    if slot.choices.is_empty() || slot.value.is_empty() {
        return None;
    }
    if slot.kind != SlotKind::Choice && verb != Verb::Expose {
        return None;
    }
    let typed = slot.value.to_lowercase();
    let hits: Vec<&String> = slot
        .choices
        .iter()
        .filter(|c| c.starts_with(&typed) && c.len() > typed.len())
        .collect();
    if hits.len() != 1 {
        return None;
    }
    Some(format!(
        "{}{}",
        &p.text[..p.text.len() - slot.value.len()],
        hits[0]
    ))
}

/// Enter on input that is not yet a whole command: the input moved on to the next slot
/// (`redirect api.test/v1/*` → `redirect api.test/v1/* → `). None when the current slot is
/// still empty or there is no next slot.
pub fn next_step(input: &str) -> Option<String> {
    let p = parse_command(input);
    if p.verb.is_none() || p.problem.is_some() {
        return None;
    }
    let current = p.current?;
    let next = p.slots.get(current + 1)?;
    if p.slots[current].value.is_empty() {
        return None;
    }
    let base = p.text.trim_end();
    Some(if next.arrow {
        format!("{base} → ")
    } else {
        format!("{base} ")
    })
}

/// The input with the value of one slot replaced, as when a suggestion is accepted. Later slots are kept.
pub fn with_slot_value(input: &str, slot: usize, value: &str) -> String {
    let p = parse_command(input);
    let Some(verb) = p.verb else {
        return input.to_string();
    };
    if slot >= p.slots.len() {
        return input.to_string();
    }
    let mut values: Vec<String> = p.slots.iter().map(|s| s.value.clone()).collect();
    values[slot] = value.trim().to_string();
    let head = if p.rest.is_empty() {
        format!("{} ", p.text.trim_end())
    } else {
        p.text[..p.text.len() - p.rest.len()].to_string()
    };
    if has_arrow(verb) {
        let (left, right) = (&values[0], &values[1]);
        if right.is_empty() {
            return format!("{head}{left}");
        }
        let left = if left.is_empty() {
            String::new()
        } else {
            format!("{left} ")
        };
        return format!("{head}{left}→ {right}");
    }
    let rest: Vec<&str> = values
        .iter()
        .filter(|v| !v.is_empty())
        .map(String::as_str)
        .collect();
    format!("{head}{}", rest.join(" "))
}

/// A URL pattern as a rule stores it: one typed without a scheme gets a leading `*://`, so
/// that in wildcard mode it matches http and https alike; one with a scheme is kept.
pub fn stored_pattern(url: &str) -> String {
    let t = url.trim();
    let lower = t.to_lowercase();
    let has_scheme = ["http://", "https://", "ws://", "wss://", "*://"]
        .iter()
        .any(|p| lower.starts_with(p));
    if has_scheme {
        t.to_string()
    } else {
        format!("*://{t}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(input: &str) -> Option<Command> {
        parse_command(input).command
    }
    fn find(text: &str) -> Option<Command> {
        Some(Command::Find { text: text.into() })
    }
    fn s(x: &str) -> Option<String> {
        Some(x.to_string())
    }
    fn mock(url: Option<&str>, path: Option<&str>) -> Option<Command> {
        Some(Command::Mock {
            url: url.map(String::from),
            path: path.map(String::from),
        })
    }
    fn capture(action: CaptureAction) -> Option<Command> {
        Some(Command::Capture { action })
    }
    fn expose(port: Option<u16>, host: Option<&str>, host_port: Option<u16>) -> Option<Command> {
        Some(Command::Expose {
            port,
            host: host.map(String::from),
            host_port,
        })
    }
    fn labels(p: &Parsed) -> Vec<&str> {
        p.slots.iter().map(|x| x.label.as_str()).collect()
    }
    fn values(p: &Parsed) -> Vec<&str> {
        p.slots.iter().map(|x| x.value.as_str()).collect()
    }
    fn verbs(list: &[VerbInfo]) -> Vec<&'static str> {
        list.iter().map(|v| v.verb.name()).collect()
    }

    // ---- VERBS ----

    #[test]
    fn verbs_lists_the_verbs_in_order() {
        assert_eq!(
            verbs(&VERBS),
            [
                "capture", "find", "mock", "redirect", "script", "store", "expose", "pair", "diff",
                "trace", "connect", "skip", "delegate", "settings", "theme", "layout", "sources",
                "follow", "update"
            ]
        );
    }

    #[test]
    fn verbs_uses_the_corrected_syntax_for_trace_and_connect() {
        let syntax = |v: Verb| VERBS.iter().find(|i| i.verb == v).unwrap().syntax;
        assert_eq!(syntax(Verb::Trace), "trace [text]");
        let machine = if cfg!(windows) { "pc" } else { "mac" };
        assert_eq!(
            syntax(Verb::Connect),
            format!("connect {machine} | android | ios | agents")
        );
    }

    // ---- capture ----

    #[test]
    fn capture_shows_pauses_resumes_clears() {
        assert_eq!(cmd("capture"), capture(CaptureAction::Show));
        assert_eq!(cmd("capture pause"), capture(CaptureAction::Pause));
        assert_eq!(cmd("capture resume"), capture(CaptureAction::Resume));
        assert_eq!(cmd("capture clear"), capture(CaptureAction::Clear));
    }

    #[test]
    fn capture_names_the_choices_for_a_bad_word() {
        let p = parse_command("capture stop");
        assert_eq!(p.command, None);
        assert!(p.problem.unwrap().contains("pause, resume or clear"));
    }

    // ---- find, jump and the fallback ----

    #[test]
    fn find_with_and_without_text() {
        assert_eq!(cmd("find"), find(""));
        assert_eq!(cmd("find  hello world "), find("hello world"));
    }

    #[test]
    fn a_bare_number_jumps() {
        assert_eq!(cmd("238"), Some(Command::Jump { id: 238 }));
        assert_eq!(cmd("#238"), Some(Command::Jump { id: 238 }));
    }

    #[test]
    fn zero_is_not_a_flow_so_it_searches() {
        assert_eq!(cmd("0"), find("0"));
    }

    #[test]
    fn any_other_first_word_searches_the_whole_input() {
        assert_eq!(cmd("  api.shop.test/v1  "), find("api.shop.test/v1"));
        assert_eq!(cmd("238 foo"), find("238 foo"));
    }

    #[test]
    fn empty_input_is_nothing() {
        assert_eq!(cmd(""), None);
        assert_eq!(cmd("   "), None);
    }

    #[test]
    fn a_partly_typed_verb_has_no_verb_and_falls_back_to_find() {
        let p = parse_command("stu");
        assert_eq!(p.verb, None);
        assert_eq!(p.command, find("stu"));
        assert_eq!(p.rest, "stu");
        assert_eq!(p.current, None);
    }

    #[test]
    fn find_a_arrow_b_is_left_alone() {
        let p = parse_command("find a -> b");
        assert_eq!(p.text, "find a -> b");
        assert_eq!(p.command, find("a -> b"));
    }

    // ---- mock ----

    #[test]
    fn mock_bare() {
        assert_eq!(cmd("mock"), mock(None, None));
    }
    #[test]
    fn mock_with_a_url() {
        assert_eq!(cmd("mock api.x/y"), mock(Some("api.x/y"), None));
    }
    #[test]
    fn mock_with_a_url_and_a_path_with_spaces() {
        assert_eq!(
            cmd("mock api.x/y → ~/My Mocks/a.json"),
            mock(Some("api.x/y"), Some("~/My Mocks/a.json"))
        );
    }
    #[test]
    fn mock_an_arrow_with_nothing_after_is_not_whole() {
        let p = parse_command("mock api.x/y →");
        assert_eq!(p.command, None);
        assert_eq!(p.problem, None);
    }
    #[test]
    fn mock_slots_and_current_at_each_stage() {
        let mut p = parse_command("mock ");
        assert_eq!(p.verb, Some(Verb::Mock));
        assert_eq!(labels(&p), ["url", "file | folder"]);
        assert_eq!(
            p.slots.iter().map(|x| x.arrow).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(p.slots[0].question, "which requests?");
        assert_eq!(p.current, Some(0));
        assert_eq!(p.slots[0].value, "");
        p = parse_command("mock api.x/y");
        assert_eq!(p.current, Some(0));
        assert_eq!(p.slots[0].value, "api.x/y");
        p = parse_command("mock api.x/y → ");
        assert_eq!(p.current, Some(1));
        assert_eq!(p.slots[1].value, "");
        assert_eq!(p.command, None);
        p = parse_command("mock api.x/y → file.json");
        assert_eq!(p.current, Some(1));
        assert_eq!(p.slots[0].value, "api.x/y");
        assert_eq!(p.slots[1].value, "file.json");
        assert_eq!(p.slots[1].kind, SlotKind::Path);
    }

    // ---- redirect ----

    #[test]
    fn redirect_bare_opens_redirects() {
        assert_eq!(
            cmd("redirect"),
            Some(Command::Redirect {
                url: None,
                to: None
            })
        );
    }
    #[test]
    fn redirect_a_url_alone_is_not_whole_and_next_step_adds_the_arrow() {
        assert_eq!(cmd("redirect api.test/v1/*"), None);
        assert_eq!(
            next_step("redirect api.test/v1/*"),
            s("redirect api.test/v1/* → ")
        );
    }
    #[test]
    fn redirect_keeps_the_target_as_typed() {
        assert_eq!(
            cmd("redirect a.test → localhost:3000"),
            Some(Command::Redirect {
                url: s("a.test"),
                to: s("localhost:3000")
            })
        );
        assert_eq!(
            cmd("redirect a.test → https://b.test/x?y=1"),
            Some(Command::Redirect {
                url: s("a.test"),
                to: s("https://b.test/x?y=1")
            })
        );
    }
    #[test]
    fn redirect_slots() {
        let p = parse_command("redirect a.test → b");
        let got: Vec<_> = p
            .slots
            .iter()
            .map(|x| (x.label.as_str(), x.kind, x.arrow))
            .collect();
        assert_eq!(
            got,
            [
                ("url", SlotKind::Url, false),
                ("host", SlotKind::Target, true)
            ]
        );
    }

    // ---- script ----

    #[test]
    fn script_bare_and_with_url() {
        assert_eq!(cmd("script"), Some(Command::Script { url: None }));
        assert_eq!(
            cmd("script api.test/*"),
            Some(Command::Script {
                url: s("api.test/*")
            })
        );
    }

    // ---- store ----

    #[test]
    fn store_bare_opens_the_store() {
        assert_eq!(cmd("store"), Some(Command::Store { key: None }));
        assert_eq!(cmd("store "), Some(Command::Store { key: None }));
    }
    #[test]
    fn store_clear_empties_it_in_any_case() {
        assert_eq!(cmd("store clear"), Some(Command::ClearStore));
        assert_eq!(cmd("Store CLEAR "), Some(Command::ClearStore));
    }
    #[test]
    fn store_a_key_is_all_of_the_rest_as_typed() {
        assert_eq!(
            cmd("store session:Token"),
            Some(Command::Store {
                key: s("session:Token")
            })
        );
        assert_eq!(
            cmd("store  my key "),
            Some(Command::Store { key: s("my key") })
        );
        // Only the word alone clears.
        assert_eq!(
            cmd("store clear all"),
            Some(Command::Store {
                key: s("clear all")
            })
        );
        assert_eq!(
            cmd("store clears"),
            Some(Command::Store { key: s("clears") })
        );
    }
    #[test]
    fn store_has_one_optional_key_slot_that_offers_clear() {
        let p = parse_command("store tok");
        assert_eq!(labels(&p), ["key | clear"]);
        assert_eq!(values(&p), ["tok"]);
        assert_eq!(p.current, Some(0));
        assert_eq!(p.slots[0].kind, SlotKind::Key);
        assert!(p.slots[0].optional);
        assert_eq!(p.slots[0].choices, ["clear"]);
        assert_eq!(p.slots[0].question, "which key?");
        assert_eq!(p.problem, None);
    }
    #[test]
    fn store_is_a_verb_of_its_own_after_script() {
        assert_eq!(matching_verbs("st").len(), 1);
        assert_eq!(matching_verbs("st")[0].verb, Verb::Store);
        assert_eq!(complete_word("st"), s("store "));
        // `s` still completes the first `s` verb in order.
        assert_eq!(complete_word("s"), s("script "));
        let info = VERBS.iter().find(|v| v.verb == Verb::Store).unwrap();
        assert_eq!(info.syntax, "store [key | clear]");
        assert_eq!(info.does, "What scripts keep between runs");
        // Nothing to complete in the key slot, and no next slot to move to.
        assert_eq!(complete_word("store cl"), None);
        assert_eq!(next_step("store hits"), None);
        assert_eq!(with_slot_value("store h", 0, "hits"), "store hits");
        assert_eq!(with_slot_value("store ", 0, "hits"), "store hits");
    }

    // ---- expose ----

    #[test]
    fn expose_bare() {
        assert_eq!(cmd("expose"), expose(None, None, None));
    }
    #[test]
    fn expose_a_port_alone_is_not_whole_next_step_adds_the_arrow() {
        assert_eq!(cmd("expose 8888"), None);
        assert_eq!(next_step("expose 8888"), s("expose 8888 → "));
    }
    #[test]
    fn expose_any() {
        assert_eq!(cmd("expose 8888 → any"), expose(Some(8888), None, None));
    }
    #[test]
    fn expose_host_and_host_port() {
        assert_eq!(
            cmd("expose 8888 → api.test"),
            expose(Some(8888), Some("api.test"), None)
        );
        assert_eq!(
            cmd("expose 8888 → api.test:8443"),
            expose(Some(8888), Some("api.test"), Some(8443))
        );
    }
    #[test]
    fn expose_slots_carry_the_any_choice() {
        let p = parse_command("expose 80 → ");
        assert_eq!(labels(&p), ["port", "host | any"]);
        assert_eq!(p.slots[1].choices, ["any"]);
        assert_eq!(p.slots[1].kind, SlotKind::Host);
        assert_eq!(p.current, Some(1));
    }
    #[test]
    fn expose_a_bad_port_is_a_problem() {
        for bad in [
            "expose abc",
            "expose 0",
            "expose 70000",
            "expose 80.5",
            "expose abc → any",
        ] {
            let p = parse_command(bad);
            assert_eq!(p.command, None, "{bad}");
            assert_eq!(
                p.problem.as_deref(),
                Some("A port is a number from 1 to 65535"),
                "{bad}"
            );
        }
        assert!(parse_command("expose 80 → h:99999")
            .problem
            .unwrap()
            .contains("port"));
    }

    // ---- pair ----

    #[test]
    fn pair_bare_and_with_port() {
        assert_eq!(cmd("pair"), Some(Command::Pair { port: None }));
        assert_eq!(cmd("pair 8080"), Some(Command::Pair { port: Some(8080) }));
    }
    #[test]
    fn pair_bad_port() {
        let p = parse_command("pair 99999");
        assert_eq!(p.command, None);
        assert!(p.problem.unwrap().contains("port"));
    }
    #[test]
    fn pair_the_port_is_optional() {
        assert!(parse_command("pair ").slots[0].optional);
    }

    // ---- diff ----

    fn diff(a: Option<u64>, b: Option<u64>) -> Option<Command> {
        Some(Command::Diff { a, b })
    }

    #[test]
    fn diff_bare() {
        assert_eq!(cmd("diff"), diff(None, None));
    }
    #[test]
    fn diff_one_flow_is_not_whole() {
        assert_eq!(cmd("diff 12"), None);
        assert_eq!(next_step("diff 12"), s("diff 12 "));
    }
    #[test]
    fn diff_two_flows_hash_optional() {
        assert_eq!(cmd("diff 12 13"), diff(Some(12), Some(13)));
        assert_eq!(cmd("diff #12 #13"), diff(Some(12), Some(13)));
        assert_eq!(cmd("diff #12 13"), diff(Some(12), Some(13)));
    }
    #[test]
    fn diff_current_moves_on_after_a_space() {
        assert_eq!(parse_command("diff 12").current, Some(0));
        assert_eq!(parse_command("diff 12 ").current, Some(1));
        assert_eq!(values(&parse_command("diff 12 13")), ["12", "13"]);
    }
    #[test]
    fn diff_bad_numbers_and_extra_words_are_problems() {
        assert!(parse_command("diff x").problem.unwrap().contains("flow"));
        assert!(parse_command("diff 0 1").problem.unwrap().contains("flow"));
        assert!(parse_command("diff 1 2 3").problem.is_some());
        assert_eq!(parse_command("diff 1 2 3").command, None);
    }

    // ---- trace, connect, skip ----

    #[test]
    fn trace() {
        assert_eq!(
            cmd("trace"),
            Some(Command::Trace {
                text: String::new()
            })
        );
        assert_eq!(
            cmd("trace checkout flow"),
            Some(Command::Trace {
                text: "checkout flow".into()
            })
        );
    }
    #[test]
    fn connect() {
        assert_eq!(cmd("connect"), Some(Command::Connect { card: None }));
        for (word, card) in [
            ("mac", Card::Mac),
            ("android", Card::Android),
            ("ios", Card::Ios),
            ("agents", Card::Agents),
        ] {
            assert_eq!(
                cmd(&format!("connect {word}")),
                Some(Command::Connect { card: Some(card) })
            );
        }
        // On Windows the card of this machine is called "pc".
        assert_eq!(
            cmd("connect pc"),
            Some(Command::Connect {
                card: Some(Card::Mac)
            })
        );
    }
    #[test]
    fn connect_with_a_bad_word_names_the_choices() {
        let p = parse_command("connect windows");
        assert_eq!(p.command, None);
        assert_eq!(
            p.problem.as_deref(),
            Some("connect takes mac, android, ios or agents")
        );
    }
    #[test]
    fn skip() {
        assert_eq!(cmd("skip"), Some(Command::Skip { host: None }));
        assert_eq!(
            cmd("skip bank.test"),
            Some(Command::Skip {
                host: s("bank.test")
            })
        );
    }

    // ---- delegate, follow, theme, layout ----

    #[test]
    fn delegate() {
        assert_eq!(cmd("delegate on"), Some(Command::Delegate { on: true }));
        assert_eq!(cmd("delegate off"), Some(Command::Delegate { on: false }));
        assert_eq!(cmd("delegate"), None);
        assert_eq!(parse_command("delegate").problem, None);
    }
    #[test]
    fn follow() {
        assert_eq!(cmd("follow on"), Some(Command::Follow { on: true }));
        assert_eq!(cmd("follow off"), Some(Command::Follow { on: false }));
        assert_eq!(cmd("follow"), None);
    }
    #[test]
    fn theme() {
        for t in [
            "dark", "light", "dim", "contrast", "paper", "tide", "system",
        ] {
            assert_eq!(
                cmd(&format!("theme {t}")),
                Some(Command::Theme {
                    theme: parse_theme_choice(Some(t)).expect(t)
                })
            );
        }
        assert_eq!(cmd("theme"), None);
        assert_eq!(
            parse_command("theme blue").problem.as_deref(),
            Some("theme takes dark, light, dim, contrast, paper, tide or system")
        );
    }
    #[test]
    fn layout() {
        for (word, layout) in [
            ("right", LayoutChoice::Right),
            ("bottom", LayoutChoice::Bottom),
            ("hidden", LayoutChoice::Hidden),
        ] {
            assert_eq!(
                cmd(&format!("layout {word}")),
                Some(Command::Layout { layout })
            );
        }
        assert_eq!(cmd("layout"), None);
        assert!(parse_command("layout left")
            .problem
            .unwrap()
            .contains("right, bottom or hidden"));
    }
    #[test]
    fn choice_slots() {
        let p = parse_command("theme ");
        assert_eq!(p.slots.len(), 1);
        assert_eq!(p.slots[0].kind, SlotKind::Choice);
        assert_eq!(
            p.slots[0].choices,
            ["dark", "light", "dim", "contrast", "paper", "tide", "system"]
        );
        assert_eq!(
            p.slots[0].label,
            "dark | light | dim | contrast | paper | tide | system"
        );
    }

    // ---- settings, sources, update ----

    #[test]
    fn settings_sources_update_are_whole_and_take_no_slots() {
        for (word, command) in [
            ("settings", Command::Settings),
            ("sources", Command::Sources),
            ("update", Command::Update),
        ] {
            let p = parse_command(word);
            assert_eq!(p.command, Some(command));
            assert!(p.slots.is_empty());
            assert_eq!(p.current, None);
        }
    }
    #[test]
    fn settings_extra_words_are_a_problem() {
        let p = parse_command("settings foo");
        assert_eq!(p.command, None);
        assert!(p.problem.unwrap().contains("nothing more"));
    }

    // ---- arrows and case ----

    #[test]
    fn accepts_arrow_gt_to_and_unicode_arrow() {
        let want = mock(Some("a.test"), Some("f.json"));
        for input in [
            "mock a.test -> f.json",
            "mock a.test->f.json",
            "mock a.test > f.json",
            "mock a.test>f.json",
            "mock a.test to f.json",
            "mock a.test → f.json",
        ] {
            let p = parse_command(input);
            assert_eq!(p.command, want, "{input}");
            assert_eq!(p.text, "mock a.test → f.json", "{input}");
        }
    }
    #[test]
    fn keeps_the_trailing_space_after_the_arrow() {
        assert_eq!(parse_command("mock a.test -> ").text, "mock a.test → ");
        assert_eq!(parse_command("mock a.test ->").text, "mock a.test → ");
        assert_eq!(parse_command("mock a.test to ").text, "mock a.test → ");
    }
    #[test]
    fn to_without_spaces_around_it_is_not_an_arrow() {
        assert_eq!(parse_command("mock api.to/x").text, "mock api.to/x");
        assert_eq!(
            parse_command("mock a.test to").command,
            mock(Some("a.test to"), None)
        );
    }
    #[test]
    fn only_the_first_arrow_is_replaced_an_existing_arrow_leaves_the_input_as_is() {
        assert_eq!(parse_command("mock a -> b -> c").text, "mock a → b -> c");
        assert_eq!(parse_command("mock a → b -> c").text, "mock a → b -> c");
    }
    #[test]
    fn arrows_work_for_redirect_and_expose_not_for_others() {
        assert_eq!(parse_command("redirect a > b").text, "redirect a → b");
        assert_eq!(parse_command("expose 80 to any").text, "expose 80 → any");
        assert_eq!(parse_command("script a -> b").text, "script a -> b");
        assert_eq!(parse_command("trace a to b").text, "trace a to b");
    }
    #[test]
    fn verbs_and_fixed_words_are_case_insensitive_values_are_kept() {
        assert_eq!(
            cmd("MOCK Api.X/Y -> File.JSON"),
            mock(Some("Api.X/Y"), Some("File.JSON"))
        );
        assert_eq!(cmd("Capture PAUSE"), capture(CaptureAction::Pause));
        assert_eq!(
            cmd("Theme Dark"),
            Some(Command::Theme {
                theme: ThemeChoice::Theme(crate::theme::ThemeId::Dark)
            })
        );
        assert_eq!(cmd("expose 80 → ANY"), expose(Some(80), None, None));
        assert_eq!(parse_command("Mock x").verb, Some(Verb::Mock));
    }

    // ---- verb, rest, current ----

    #[test]
    fn a_bare_verb_is_complete() {
        let p = parse_command("mock");
        assert_eq!(p.verb, Some(Verb::Mock));
        assert_eq!(p.rest, "");
        assert_eq!(p.current, Some(0));
    }
    #[test]
    fn rest_is_after_the_verb_and_its_space() {
        assert_eq!(parse_command("find hello").rest, "hello");
        assert_eq!(parse_command("theme dark").rest, "dark");
    }
    #[test]
    fn no_slots_means_no_current() {
        assert_eq!(parse_command("settings").current, None);
        assert_eq!(parse_command("hello").current, None);
    }

    // ---- matchingVerbs ----

    #[test]
    fn matching_verbs_all_for_empty_input() {
        assert_eq!(matching_verbs("").len(), VERBS.len());
        assert_eq!(matching_verbs("  ").len(), VERBS.len());
    }
    #[test]
    fn matching_verbs_by_prefix_case_insensitive() {
        assert_eq!(verbs(&matching_verbs("mo")), ["mock"]);
        assert_eq!(
            verbs(&matching_verbs("S")),
            ["script", "store", "skip", "settings", "sources"]
        );
    }
    #[test]
    fn matching_verbs_empty_once_a_verb_is_complete_or_nothing_matches() {
        assert!(matching_verbs("mock").is_empty());
        assert!(matching_verbs("mock ").is_empty());
        assert!(matching_verbs("mock x").is_empty());
        assert!(matching_verbs("zzz").is_empty());
    }

    // ---- completeWord ----

    #[test]
    fn complete_word_completes_a_verb_first_in_verbs_order() {
        assert_eq!(complete_word("mo"), s("mock "));
        assert_eq!(complete_word("m"), s("mock "));
        assert_eq!(complete_word("Th"), s("theme "));
        assert_eq!(complete_word("re"), s("redirect "));
    }
    #[test]
    fn complete_word_not_for_a_whole_verb_no_match_empty_or_multi_word_input() {
        assert_eq!(complete_word("mock"), None);
        assert_eq!(complete_word("zzz"), None);
        assert_eq!(complete_word(""), None);
        assert_eq!(complete_word("mock a"), None);
    }
    #[test]
    fn complete_word_completes_the_word_of_a_choice_slot() {
        assert_eq!(complete_word("theme da"), s("theme dark"));
        assert_eq!(complete_word("theme t"), s("theme tide"));
        assert_eq!(complete_word("layout b"), s("layout bottom"));
        assert_eq!(complete_word("connect an"), s("connect android"));
        assert_eq!(complete_word("delegate o"), None);
        assert_eq!(complete_word("capture pa"), s("capture pause"));
    }
    #[test]
    fn complete_word_not_when_ambiguous_empty_whole_or_followed_by_a_space() {
        assert_eq!(complete_word("delegate o"), None);
        assert_eq!(complete_word("theme "), None);
        assert_eq!(complete_word("theme d"), None);
        assert_eq!(complete_word("theme dark"), None);
        assert_eq!(complete_word("theme d "), None);
        assert_eq!(complete_word("theme x"), None);
    }
    #[test]
    fn complete_word_completes_any_in_expose_but_nothing_in_other_slots() {
        assert_eq!(complete_word("expose 80 → an"), s("expose 80 → any"));
        assert_eq!(complete_word("expose 80 -> an"), s("expose 80 → any"));
        assert_eq!(complete_word("expose 80 → h"), None);
        assert_eq!(complete_word("expose 80"), None);
        assert_eq!(complete_word("find th"), None);
    }

    // ---- nextStep ----

    #[test]
    fn next_step_moves_to_the_next_slot() {
        assert_eq!(next_step("mock api.x/y"), s("mock api.x/y → "));
        assert_eq!(next_step("redirect api.x/y"), s("redirect api.x/y → "));
        assert_eq!(next_step("redirect api.x/y ->"), None);
    }
    #[test]
    fn next_step_none_when_the_current_slot_is_empty_or_there_is_no_next_slot() {
        assert_eq!(next_step("redirect"), None);
        assert_eq!(next_step("redirect "), None);
        assert_eq!(next_step("redirect a → "), None);
        assert_eq!(next_step("redirect a → b"), None);
        assert_eq!(next_step("find x"), None);
        assert_eq!(next_step("hello"), None);
        assert_eq!(next_step("diff 1 2"), None);
    }
    #[test]
    fn next_step_none_on_a_problem() {
        assert_eq!(next_step("expose abc"), None);
    }

    // ---- withSlotValue ----

    #[test]
    fn with_slot_value_replaces_the_url_and_keeps_later_slots() {
        assert_eq!(
            with_slot_value("mock api.sh → x.json", 0, "https://api.shop.test/v1/a*"),
            "mock https://api.shop.test/v1/a* → x.json"
        );
    }
    #[test]
    fn with_slot_value_ends_with_the_value_when_later_slots_are_empty() {
        assert_eq!(
            with_slot_value("mock api", 0, "https://a.test/*"),
            "mock https://a.test/*"
        );
        assert_eq!(with_slot_value("mock ", 0, "a.test/*"), "mock a.test/*");
        assert_eq!(with_slot_value("mock", 0, "a.test/*"), "mock a.test/*");
        assert_eq!(
            with_slot_value("mock api → ", 0, "a.test/*"),
            "mock a.test/*"
        );
    }
    #[test]
    fn with_slot_value_replaces_the_second_slot() {
        assert_eq!(
            with_slot_value("mock a.test → old", 1, "new.json"),
            "mock a.test → new.json"
        );
        assert_eq!(
            with_slot_value("redirect a.test → ", 1, "b.test"),
            "redirect a.test → b.test"
        );
    }
    #[test]
    fn with_slot_value_works_for_single_slot_verbs_and_diff() {
        assert_eq!(
            with_slot_value("script ap", 0, "api.test/*"),
            "script api.test/*"
        );
        assert_eq!(with_slot_value("diff 1 2", 0, "9"), "diff 9 2");
        assert_eq!(with_slot_value("diff 1 ", 1, "2"), "diff 1 2");
    }
    #[test]
    fn with_slot_value_leaves_input_without_a_verb_or_a_slot_unchanged() {
        assert_eq!(with_slot_value("hello", 0, "x"), "hello");
        assert_eq!(with_slot_value("settings", 0, "x"), "settings");
        assert_eq!(with_slot_value("mock a", 5, "x"), "mock a");
    }

    // ---- storedPattern ----

    #[test]
    fn stored_pattern_adds_scheme_wildcard_to_a_bare_pattern() {
        assert_eq!(stored_pattern("api.test/v1/*"), "*://api.test/v1/*");
        assert_eq!(stored_pattern("  api.test  "), "*://api.test");
    }
    #[test]
    fn stored_pattern_keeps_a_scheme() {
        for u in [
            "http://a.test/x",
            "https://a.test/x",
            "ws://a.test",
            "wss://a.test",
            "*://a.test/*",
        ] {
            assert_eq!(stored_pattern(u), u);
        }
        assert_eq!(stored_pattern(" https://a.test "), "https://a.test");
    }

    // ---- never throws ----

    #[test]
    fn never_panics_parses_completes_and_steps_through_everything() {
        let odd: Vec<String> = [
            "",
            " ",
            "   ",
            "→",
            "->",
            ">",
            " to ",
            "mock →",
            "mock ->",
            "mock > > >",
            "expose → → →",
            "diff   ",
            "diff # #",
            "#",
            "###",
            "mock \t\n x",
            "\u{0}",
            "💥 mock",
            "theme   \t",
        ]
        .iter()
        .map(|x| x.to_string())
        .chain([
            "x".repeat(100000),
            format!("mock {}→ {}", "a ".repeat(5000), "b ".repeat(5000)),
            format!("expose {}", "9".repeat(5000)),
            format!("diff {} 2", "1".repeat(400)),
            " ".repeat(100000),
        ])
        .collect();
        for input in &odd {
            parse_command(input);
            matching_verbs(input);
            complete_word(input);
            next_step(input);
            with_slot_value(input, 0, "v");
            with_slot_value(input, 1, "v");
            stored_pattern(input);
        }
    }
    #[test]
    fn only_an_arrow_is_not_a_command() {
        assert_eq!(cmd("mock →"), None);
        assert_eq!(cmd("expose →"), None);
    }
}
