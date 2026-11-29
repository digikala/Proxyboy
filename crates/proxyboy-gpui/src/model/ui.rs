//! The types of `src/store/ui.ts`. WP2 ports the types only; the `Ui` entity with its
//! state and behaviour is WP7, once the filter and pin types of `src/lib/filters.ts` and
//! `src/lib/pins.ts` (WP4) are in `logic/`. The theme is not here: it is the gpui
//! global `theme::AppTheme` (ARCHITECTURE.md §4).

// Used by the views of WP7 on.
#![allow(dead_code)]

use proxy_core::rules::{MockRule, RedirectRule, ScriptRule};
use proxy_core::TraceLevel;

/// The one modal left: every tool is a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    Update,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DetailLayout {
    Bottom,
    #[default]
    Right,
    Hidden,
}

/// The tools whose screen is a list of rules with an editor beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleToolView {
    Mock,
    Redirect,
    Script,
    Expose,
}

/// What fills the window between the top bar and the status bar: capture (the home
/// view), or a tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Capture,
    Trace,
    Diff,
    Connect,
    Rule(RuleToolView),
}

/// A part of the Connect screen that can be scrolled to and brought into focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectPart {
    Mac,
    Android,
    Ios,
    Agents,
    Settings,
    Skip,
}

/// A rule that is not saved yet, handed to its tool's screen to be edited: what a flow
/// action makes.
#[derive(Clone, Debug)]
pub enum ToolDraft {
    Mock {
        rule: MockRule,
        /// What the mock's file will hold.
        content: String,
    },
    Redirect {
        rule: RedirectRule,
    },
    Script {
        rule: ScriptRule,
    },
}

/// What a tool's screen is asked to show: one of its rules, or a new one. ui.ts's `seq`
/// is not needed: the request is an event the screen takes (ARCHITECTURE.md §4).
#[derive(Clone, Debug)]
pub struct ToolRequest {
    pub tool: RuleToolView,
    pub rule_id: Option<String>,
    pub draft: Option<ToolDraft>,
    /// Exposed ports only: bring the pair panel into focus, for this local port when one
    /// is named.
    pub pair: Option<PairRequest>,
}

/// `pair: { port: number | null }` of `ToolRequest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairRequest {
    pub port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TraceFilter {
    /// Rows must contain this text: a trace line's message, tag or data, or a request's URL.
    pub text: String,
    /// Trace levels to show; empty shows all.
    pub levels: Vec<TraceLevel>,
    /// Tags to show; empty shows all.
    pub tags: Vec<String>,
    pub show_requests: bool,
}

impl Default for TraceFilter {
    fn default() -> Self {
        Self {
            text: String::new(),
            levels: Vec::new(),
            tags: Vec::new(),
            show_requests: true,
        }
    }
}

/// The toast's time on screen (ui.ts `showToast`).
pub const TOAST_MS: u64 = 2600;
