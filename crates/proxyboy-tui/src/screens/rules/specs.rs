//! The `SPEC` of each rule tool, from `crates/proxyboy-app/src/screens/rules/specs.rs`,
//! with what each tool's screen hands `rule_screen` (`RuleScreenProps` of the app's
//! `screens/{mock,redirect,script,expose}/mod.rs`): where its rules live, its switch, how
//! a new rule starts, why a draft cannot be saved, the list's two lines, the title, the
//! chip, the status bar's summary and the rail.
//!
//! The tools' own panels (the mock's file card, the redirect's target, the script's
//! editor, the port's form) are WP12–WP15; `panel` names the placeholder the editor shows
//! for them until then. What a tool checks or normalises before saving is here already,
//! since Ctrl+S goes through it.

use proxyboy_core::rules::matcher::Matcher;
use proxyboy_core::rules::{ExposedPort, MockRule, MockTarget, RedirectRule, ScriptRule};
use proxyboy_core::{FlowSummary, Rules};
use proxyboy_logic::drafts::{new_exposed_port, new_mock_rule, new_redirect_rule, new_script_rule};
use proxyboy_logic::expose_parts::{
    expose_problem, free_port, normalize_expose, port_state, reach_line, row_line, PortState,
};
use proxyboy_logic::format::{format_clock_local, new_id};
use proxyboy_logic::redirect_parts::{normalize_redirect, redirect_problem};
use proxyboy_logic::tools::{has_name, mock_target, redirect_target};

use crate::model::app::AppModel;
use crate::model::rules::RuleBase;
use crate::model::ui::{RuleToolView, ToolDraft};
use crate::model::Model;
use crate::widgets::live_chip::Tone;

/// A colour of a run of the title or of a state in the list, when not the text's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Muted,
    Faint,
    Warn,
    Err,
}

/// A run of the title: its text and, when not the text colour, its colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub ink: Option<Ink>,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Self {
        Run {
            text: text.into(),
            ink: None,
        }
    }

    pub fn inked(text: impl Into<String>, ink: Ink) -> Self {
        Run {
            text: text.into(),
            ink: Some(ink),
        }
    }
}

/// A rule's two lines in the list; `state` replaces the count of a rule that is on where
/// a number says too little (an exposed port that could not open), with its colour and
/// its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowLines {
    pub matches: String,
    pub target: String,
    pub state: Option<(String, Option<Ink>, String)>,
}

/// The chip beside the title, where a tool's state is more than on or off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chip {
    Live {
        text: String,
        tone: Tone,
        title: Option<String>,
    },
    Label(String),
}

/// The right rail of the editor.
#[derive(Clone, Copy)]
pub enum Rail {
    /// `LastFlows`: the caption, what stands between a flow's number and its duration,
    /// and the note with the tool's tag at its end.
    LastFlows {
        caption: &'static str,
        middle: fn(&FlowSummary) -> String,
        note: &'static str,
        tag: &'static str,
    },
    /// The tool's own rail until its package; `stop` when it will take the focus.
    Placeholder { label: &'static str, stop: bool },
    /// A text of the tool's own (Scripting's reference, WP14): its rows at a width, and
    /// how it draws with the rows scrolled away above it and whether it has the focus. A
    /// Tab stop, so the keyboard scrolls it where it does not fit.
    Text {
        height: fn(u16) -> u16,
        draw: fn(&mut ratatui::Frame, ratatui::layout::Rect, u16, bool, &crate::theme::Theme),
    },
}

/// The matcher of a tool's rule and what the matcher fields show around it.
#[derive(Clone, Copy)]
pub struct MatcherSpec<T> {
    pub get: fn(&T) -> &Matcher,
    pub get_mut: fn(&mut T) -> &mut Matcher,
    /// The caption over the fields; None for none.
    pub caption: Option<&'static str>,
    /// The line under the fields about what the tool does with the match.
    pub hint: Option<&'static str>,
}

/// Everything the scaffold needs to know about one tool.
pub struct RuleSpec<T: RuleBase> {
    pub tool: RuleToolView,
    pub list: fn(&Rules) -> &[T],
    pub with_list: fn(&mut Rules, Vec<T>),
    /// The tool's own switch: off, none of its rules applies.
    pub enabled: fn(&Rules) -> bool,
    pub with_enabled: fn(&mut Rules, bool),
    pub create: fn(&AppModel) -> T,
    /// The rule of a flow action's draft, when the draft is this tool's.
    pub draft: fn(&ToolDraft) -> Option<T>,
    /// Why the draft cannot be saved as it is, in a sentence for a toast.
    pub validate: fn(&T, &AppModel) -> Option<String>,
    /// What the rule is saved as (`prepare` without the mock's file, WP12).
    pub prepare: fn(T) -> T,
    pub matcher: Option<MatcherSpec<T>>,
    /// The screen's title: "Mocks".
    pub title: &'static str,
    /// One line on what the tool does, under the title.
    pub description: &'static str,
    /// What one rule is called: "mock", "redirect", "script".
    pub noun: &'static str,
    /// The command that makes one, shown when the list is empty.
    pub command: &'static str,
    /// What the count beside the title counts: "answered", "sent", "runs".
    pub counted: &'static str,
    pub row: fn(&T, &AppModel) -> RowLines,
    /// The editor's title for a rule without a name: what it matches.
    pub heading: fn(&T) -> Vec<Run>,
    /// Replaces the chip beside the title for a saved rule; gets the rule and its count.
    pub chip: Option<fn(&T, usize, &AppModel) -> Chip>,
    /// The left of the status bar: "3 mocks on · 66 flows answered locally".
    pub status: fn(&Model) -> String,
    pub rail: Rail,
    /// The tool's own panel in the editor until its package lands.
    pub panel: &'static str,
    /// The tool's own panel once its package has one; None keeps the placeholder.
    pub tool_panel: Option<ToolPanel<T>>,
    /// The tool's own rail (Exposed ports' pair panel, WP15), in place of `rail`. Its
    /// controls are the panel's stops too, and its keys, clicks and pastes the panel's.
    pub tool_rail: Option<ToolRail<T>>,
}

/// The rows of a control of a tool's own panel or rail at a width.
pub type RowsOf<T> = fn(
    &crate::model::rules::RuleEditor<T>,
    crate::model::rules::RuleStop,
    u16,
) -> Option<(u16, u16)>;

/// What the scaffold calls for a tool's own rail (WP15).
pub struct ToolRail<T: RuleBase> {
    /// The columns it wants beside the editor; under it when there are fewer.
    pub width: fn(&crate::model::rules::RuleEditor<T>) -> u16,
    /// The rows it takes at a width.
    pub height: fn(&crate::model::rules::RuleEditor<T>, u16) -> u16,
    /// Whether a stop of the panel's is in the rail, to keep the rail in view.
    pub owns: fn(crate::model::rules::RuleStop) -> bool,
    /// The rows of a control within the rail at a width.
    pub rows_of: RowsOf<T>,
    /// Draws the rail in a `Rect` as tall as `height` minus the rows scrolled away above
    /// it (the `u16`); the bottom may be cut off too.
    pub draw: fn(
        &mut ratatui::Frame,
        ratatui::layout::Rect,
        u16,
        &mut crate::model::rules::RuleEditor<T>,
        &mut super::editor::Env,
        &crate::theme::Theme,
    ),
}

/// What the scaffold calls for a tool's own panel (WP12–WP15), in place of `panel`'s
/// placeholder. Its controls are `RuleStop`s of the tool's; `stops` lists them in Tab
/// order and is how the scaffold tells them from its own.
pub struct ToolPanel<T: RuleBase> {
    pub stops: fn(&crate::model::rules::RuleEditor<T>) -> Vec<crate::model::rules::RuleStop>,
    /// Whether the control is a field (or an open list) that keeps typed keys.
    pub typing: fn(&crate::model::rules::RuleEditor<T>, crate::model::rules::RuleStop) -> bool,
    /// After the editor's own `sync`, every message.
    pub sync: fn(&mut crate::model::rules::RuleEditor<T>, &mut super::editor::Env),
    /// A host answer, before the model applies it.
    pub answered: fn(
        &mut crate::model::rules::RuleEditor<T>,
        &mut super::editor::Env,
        &crate::msg::HostResult,
    ),
    /// The rows the panel takes at a width.
    pub height: fn(&mut crate::model::rules::RuleEditor<T>, &mut super::editor::Env, u16) -> u16,
    /// The rows of a control within the panel at a width, to keep it in view.
    pub rows_of: RowsOf<T>,
    /// Draws the panel in a `Rect` as tall as `height` minus the rows scrolled away
    /// above it (the `u16`); the bottom may be cut off too.
    pub draw: fn(
        &mut ratatui::Frame,
        ratatui::layout::Rect,
        u16,
        &mut crate::model::rules::RuleEditor<T>,
        &mut super::editor::Env,
        &crate::theme::Theme,
    ),
    /// An open list of the panel's, over everything.
    pub draw_popups: fn(
        &mut ratatui::Frame,
        ratatui::layout::Rect,
        &crate::model::rules::RuleEditor<T>,
        &crate::theme::Theme,
    ),
    /// A key while one of its controls has the focus; false when it is not the panel's.
    pub key: fn(
        &mut crate::model::rules::RuleEditor<T>,
        &mut super::editor::Env,
        crate::model::rules::RuleStop,
        &crossterm::event::KeyEvent,
        &crossterm::event::Event,
    ) -> bool,
    /// A mouse event anywhere on the screen, first; true when the panel took it (an
    /// open list's click, one of its controls).
    pub mouse: fn(
        &mut crate::model::rules::RuleEditor<T>,
        &mut super::editor::Env,
        &crossterm::event::MouseEvent,
        &crossterm::event::Event,
    ) -> bool,
    pub paste: fn(
        &mut crate::model::rules::RuleEditor<T>,
        &mut super::editor::Env,
        crate::model::rules::RuleStop,
        &str,
    ),
}

/// `${n} ${n === 1 ? one : many}`, as each tool's screen writes it.
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The tool's rules as saved and its switch, from the model.
fn saved<'a, T: RuleBase>(model: &'a Model, spec: &RuleSpec<T>) -> (&'a [T], bool) {
    match &model.app.rules {
        Some(rules) => ((spec.list)(rules), (spec.enabled)(rules)),
        None => (&[], true),
    }
}

/// "N <nouns> on · N flows <done>", or nothing on while the tool is off.
fn summary<T: RuleBase>(model: &Model, spec: &RuleSpec<T>, many: &str, done: &str) -> String {
    let (list, enabled) = saved(model, spec);
    let live: Vec<&T> = if enabled {
        list.iter().filter(|rule| rule.enabled()).collect()
    } else {
        Vec::new()
    };
    let stats = &model.rules.stats;
    let count: usize = live.iter().map(|rule| stats.stat(rule.id()).count).sum();
    format!(
        "{} on · {} {done}",
        plural(live.len(), spec.noun, many),
        plural(count, "flow", "flows")
    )
}

// ------------------------------------------------------------------------------- Mocks

/// `targetLine` of MockScreen.tsx.
fn mock_target_line(rule: &MockRule) -> String {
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

fn mock_validate(rule: &MockRule, _: &AppModel) -> Option<String> {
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

pub const MOCK: RuleSpec<MockRule> = RuleSpec {
    tool: RuleToolView::Mock,
    list: |rules| &rules.mocks,
    with_list: |rules, mocks| rules.mocks = mocks,
    enabled: |rules| rules.mocks_enabled,
    with_enabled: |rules, enabled| rules.mocks_enabled = enabled,
    create: |_| new_mock_rule(new_id()),
    draft: |draft| match draft {
        ToolDraft::Mock { rule, .. } => Some(rule.clone()),
        _ => None,
    },
    validate: mock_validate,
    prepare: |rule| rule,
    matcher: Some(MatcherSpec {
        get: |rule| &rule.matcher,
        get_mut: |rule| &mut rule.matcher,
        caption: Some("When a request matches"),
        hint: None,
    }),
    title: "Mocks",
    description: "Matching requests never reach the server. Proxyboy answers from a file.",
    noun: "mock",
    command: "mock <url> → <file | folder>",
    counted: "answered",
    row: |rule, _| RowLines {
        matches: format!("{} {}", rule.matcher.method, rule.matcher.url),
        target: mock_target_line(rule),
        state: None,
    },
    heading: |rule| {
        let url = if rule.matcher.url.is_empty() {
            "new mock".to_string()
        } else {
            rule.matcher.url.clone()
        };
        vec![
            Run::inked(rule.matcher.method.clone(), Ink::Muted),
            Run::plain(format!(" {url}")),
        ]
    },
    chip: None,
    status: |model| {
        if !saved(model, &MOCK).1 {
            return "mocks are switched off".into();
        }
        summary(model, &MOCK, "mocks", "answered locally")
    },
    rail: Rail::LastFlows {
        caption: "Last answered",
        middle: |flow| {
            format_clock_local(flow.started_at)
                .chars()
                .take(8)
                .collect()
        },
        note: "Each one opens in capture, tagged",
        tag: "mock",
    },
    panel: "Answer with: the file card, the managed file and the delay (WP12)",
    tool_panel: Some(crate::screens::mock::PANEL),
    tool_rail: None,
};

// --------------------------------------------------------------------------- Redirects

pub const REDIRECT: RuleSpec<RedirectRule> = RuleSpec {
    tool: RuleToolView::Redirect,
    list: |rules| &rules.redirects,
    with_list: |rules, redirects| rules.redirects = redirects,
    enabled: |rules| rules.redirects_enabled,
    with_enabled: |rules, enabled| rules.redirects_enabled = enabled,
    create: |_| new_redirect_rule(new_id()),
    draft: |draft| match draft {
        ToolDraft::Redirect { rule } => Some(rule.clone()),
        _ => None,
    },
    validate: |rule, _| redirect_problem(rule).map(String::from),
    // The host field is split on blur, but Ctrl+S may come while it still has the focus.
    prepare: |rule| normalize_redirect(&rule),
    matcher: Some(MatcherSpec {
        get: |rule| &rule.matcher,
        get_mut: |rule| &mut rule.matcher,
        caption: Some("When a request matches"),
        hint: Some("Ending in /* moves everything below that path and keeps the rest of it."),
    }),
    title: "Redirects",
    description: "Matching requests go to a different server. The app never knows.",
    noun: "redirect",
    command: "redirect <url> → <host>",
    counted: "sent",
    row: |rule, _| RowLines {
        matches: rule.matcher.url.clone(),
        target: redirect_target(rule),
        state: None,
    },
    heading: |rule| {
        let url = if rule.matcher.url.is_empty() {
            "new redirect".to_string()
        } else {
            rule.matcher.url.clone()
        };
        vec![
            Run::plain(format!("{url} ")),
            Run::inked("→", Ink::Faint),
            Run::plain(format!(" {}", redirect_target(&normalize_redirect(rule)))),
        ]
    },
    chip: None,
    status: |model| summary(model, &REDIRECT, "redirects", "sent elsewhere"),
    rail: Rail::LastFlows {
        caption: "Last sent elsewhere",
        middle: |flow| flow.path.clone(),
        note: "Capture lists them under the address the app asked for, tagged",
        tag: "redirect",
    },
    panel: "Send it to, and Try it (WP13)",
    tool_panel: Some(crate::screens::redirect::PANEL),
    tool_rail: None,
};

// --------------------------------------------------------------------------- Scripting

pub const SCRIPT: RuleSpec<ScriptRule> = RuleSpec {
    tool: RuleToolView::Script,
    list: |rules| &rules.scripts,
    with_list: |rules, scripts| rules.scripts = scripts,
    enabled: |rules| rules.scripts_enabled,
    with_enabled: |rules, enabled| rules.scripts_enabled = enabled,
    create: |_| new_script_rule(new_id()),
    draft: |draft| match draft {
        ToolDraft::Script { rule } => Some(rule.clone()),
        _ => None,
    },
    validate: |rule, _| crate::screens::script::parts::validate(rule),
    prepare: |rule| rule,
    // Scripting's matcher has no caption; its ticks and "Answer without the server" are
    // the panel's (WP14).
    matcher: Some(MatcherSpec {
        get: |rule| &rule.matcher,
        get_mut: |rule| &mut rule.matcher,
        caption: None,
        hint: None,
    }),
    title: "Scripting",
    description:
        "JavaScript that changes a request on the way out, or the response on the way back.",
    noun: "script",
    command: "script <url>",
    counted: "runs",
    row: |rule, _| RowLines {
        matches: rule.matcher.url.clone(),
        target: if has_name(&rule.name) {
            format!(
                "{} · {}",
                rule.name.trim(),
                crate::screens::script::parts::when(rule)
            )
        } else {
            crate::screens::script::parts::when(rule).to_string()
        },
        state: None,
    },
    heading: |rule| {
        vec![Run::plain(if rule.matcher.url.is_empty() {
            "new script".to_string()
        } else {
            rule.matcher.url.clone()
        })]
    },
    chip: None,
    status: |model| summary(model, &SCRIPT, "scripts", "changed"),
    rail: Rail::Text {
        height: crate::screens::script::reference_height,
        draw: crate::screens::script::draw_reference,
    },
    panel: "Request and Response, and the script editor (WP14)",
    tool_panel: Some(crate::screens::script::PANEL),
    tool_rail: None,
};

// ----------------------------------------------------------------------- Exposed ports

/// The listeners the engine reports, and the tool's switch.
fn listeners(app: &AppModel) -> (&[proxyboy_core::engine::ExposedListenerStatus], bool) {
    let listeners = app
        .status
        .as_ref()
        .map_or(&[][..], |status| &status.engine.exposed_listeners[..]);
    let enabled = app
        .rules
        .as_ref()
        .is_none_or(|rules| rules.exposed_ports_enabled);
    (listeners, enabled)
}

fn expose_row(rule: &ExposedPort, app: &AppModel) -> RowLines {
    let (listeners, enabled) = listeners(app);
    let state = match port_state(rule, enabled, listeners) {
        PortState::Err(reason) => Some(("not open".to_string(), Some(Ink::Err), reason)),
        PortState::Warn(reason) => Some(("warning".to_string(), Some(Ink::Warn), reason)),
        PortState::Starting => Some(("…".to_string(), None, "Opening the port".to_string())),
        PortState::Off | PortState::Open => None,
    };
    RowLines {
        matches: format!("localhost:{}", rule.local_port),
        target: row_line(rule),
        state,
    }
}

fn expose_chip(rule: &ExposedPort, count: usize, app: &AppModel) -> Chip {
    let (listeners, enabled) = listeners(app);
    match port_state(rule, enabled, listeners) {
        PortState::Open => Chip::Live {
            text: format!("open · {}", plural(count, "flow", "flows")),
            tone: Tone::Signal,
            title: None,
        },
        PortState::Warn(reason) => Chip::Live {
            text: format!("open · {reason}"),
            tone: Tone::Warn,
            title: Some(format!(
                "{reason}. Requests to this port will fail until the remote host is corrected."
            )),
        },
        PortState::Err(reason) => Chip::Live {
            text: format!("not open · {reason}"),
            tone: Tone::Err,
            title: Some(reason),
        },
        PortState::Starting => Chip::Label("opening…".into()),
        PortState::Off => Chip::Label(if rule.enabled {
            "off: all exposed ports are switched off".into()
        } else {
            "off".into()
        }),
    }
}

/// Rules saved by earlier versions lack the newer fields of a port: serde's defaults fill
/// them, as ExposeScreen.tsx's `list` does.
pub const EXPOSE: RuleSpec<ExposedPort> = RuleSpec {
    tool: RuleToolView::Expose,
    list: |rules| &rules.exposed_ports,
    with_list: |rules, ports| rules.exposed_ports = ports,
    enabled: |rules| rules.exposed_ports_enabled,
    with_enabled: |rules, enabled| rules.exposed_ports_enabled = enabled,
    // A new port starts on the first number from 4000 up that nothing else listens on,
    // so it can be saved as it is once it has a host.
    create: |app| {
        let rule = new_exposed_port(new_id());
        let ports = app
            .rules
            .as_ref()
            .map_or(&[][..], |rules| &rules.exposed_ports[..]);
        let proxy_port = app.settings.as_ref().map(|settings| settings.port);
        ExposedPort {
            local_port: free_port(ports, proxy_port, rule.local_port),
            ..rule
        }
    },
    draft: |_| None,
    validate: |draft, app| {
        let ports = app
            .rules
            .as_ref()
            .map_or(&[][..], |rules| &rules.exposed_ports[..]);
        expose_problem(draft, ports, app.settings.as_ref().map(|s| s.port))
    },
    // Hosts pasted as URLs are split on blur, but Ctrl+S may come while the field still
    // has the focus.
    prepare: |draft| normalize_expose(&draft),
    matcher: None,
    title: "Exposed ports",
    description:
        "A local port that stands in for a remote server. No certificate needed on the device.",
    noun: "exposed port",
    command: "expose <port> → <host | any>",
    counted: "flows",
    row: expose_row,
    heading: |rule| {
        let port = if rule.local_port == 0 {
            "?".to_string()
        } else {
            rule.local_port.to_string()
        };
        vec![
            Run::plain(format!(":{port} ")),
            Run::inked("→", Ink::Faint),
            Run::plain(format!(" {}", reach_line(rule))),
        ]
    },
    chip: Some(expose_chip),
    // `${open} open · ${devices} paired`.
    status: |model| {
        let (listeners, enabled) = listeners(&model.app);
        let (list, _) = saved(model, &EXPOSE);
        let open = list
            .iter()
            .filter(|rule| {
                matches!(
                    port_state(rule, enabled, listeners),
                    PortState::Open | PortState::Warn(_)
                )
            })
            .count();
        let paired = model
            .devices
            .list
            .as_ref()
            .map_or(0, |list| list.devices.len());
        format!(
            "{} open · {} paired",
            plural(open, "port", "ports"),
            plural(paired, "device", "devices")
        )
    },
    // The pair panel is `tool_rail`; its controls are the panel's stops.
    rail: Rail::Placeholder {
        label: "Pair a device, and the paired devices (WP15)",
        stop: false,
    },
    panel: "The port, its targets, and how the app calls it (WP15)",
    tool_panel: Some(crate::screens::expose::PANEL),
    tool_rail: Some(crate::screens::expose::RAIL),
};
