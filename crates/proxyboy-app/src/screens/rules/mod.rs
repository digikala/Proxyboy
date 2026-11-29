//! The frame the rule tools share: ported from `src/features/rules/` (`RuleScreen.tsx`,
//! `useRuleEditor.ts`, `useLeaveGuard.ts`, `useRuleStats.ts`, `LastFlows.tsx`,
//! `MatcherFields.tsx`) and the `RuleList`/`RuleRow` use of `src/components/ui.tsx`.
//!
//! How a tool's screen (WP14 Mocks, WP15 Redirects, WP16 Scripting, WP17 Exposed ports)
//! plugs in, as MockScreen.tsx and the others use the React scaffold:
//!
//! 1. Its `RuleToolSpec` is in `specs` (`specs::MOCK` …): where its rules live and how a
//!    new one starts.
//! 2. Its view makes the editor in `new`, observes it, and listens to its events (the
//!    `onShow`, `onSaved`, `onRequest` options of `useRuleEditor`):
//!    ```ignore
//!    let editor = cx.new(|cx| {
//!        RuleEditor::new(specs::MOCK, &stores, cx)
//!            .validate(|rule, _| …)
//!            .prepare(|rule, cx| …)
//!    });
//!    cx.observe(&editor, |_, _, cx| cx.notify());
//!    cx.subscribe_in(&editor, window, |this, _, event: &RuleEditorEvent<MockRule>, window, cx| …);
//!    ```
//!    `extraDirty` is pushed with `RuleEditor::set_extra_dirty`. The editor clears it
//!    itself whenever it shows another rule (or the same one as saved), before `Shown`
//!    arrives; a tool sets it again in answer to `Shown` when the new rule has some.
//!
//!    `validate` and `prepare` are fixed when the editor is built, while React passed
//!    them on every render. Whatever of the tool's own state they need (Mock's file
//!    text) they read at call time through a weak handle to the tool's view, captured in
//!    the closure; they never capture a copy of it.
//! 3. Its `render` returns `rule_screen(&editor, props)` (`RuleScreenProps`: title,
//!    description, noun, command, counted, row, heading, chip), with `.status(..)`, an
//!    optional `.rail(..)` and the editor body as children. `MatcherFields`
//!    (`matcher_fields`) and `LastFlows` (`last_flows`) are there to use in them; the
//!    body is rendered only while there is a draft, as `children` in RuleScreen.tsx.
//! 4. `views/frame.rs` shows the tool's `screen` for its `View::Rule(..)`.
//! 5. To bring one of its own elements into view in the screen's scrolling column
//!    (Exposed ports' pair panel on `pair`, React's `scrollIntoView({ block: 'nearest' })`),
//!    a tool records the element's bounds as painted and calls
//!    `editor.read(cx).scroll_into_view(bounds)`.
//!
//! `unsaved_bar` and `UnsavedGuard` are the `UnsavedBar` and `useLeaveGuard` for a screen
//! with unsaved edits that is not a rule screen (Connect).

pub mod editor;
pub mod guard;
pub mod last_flows;
pub mod matcher_fields;
pub mod screen;
pub mod specs;
pub mod stats;
pub mod unsaved_bar;

use gpui::{Hsla, SharedString};
use proxyboy_core::rules::{ExposedPort, MockRule, RedirectRule, ScriptRule};
use proxyboy_core::Rules;

use crate::model::app::AppModel;
use crate::model::ui::{RuleToolView, ToolDraft};

// What a tool's package uses.
#[allow(unused_imports)]
pub use editor::{RuleEditor, RuleEditorEvent};
#[allow(unused_imports)]
pub use last_flows::last_flows;
#[allow(unused_imports)]
pub use matcher_fields::matcher_fields;
#[allow(unused_imports)]
pub use screen::{rule_screen, RowLines, RuleScreenProps};
#[allow(unused_imports)]
pub use stats::{RuleStat, RuleStats};

/// `RuleBase`: what every tool's rule has. The rest of a rule is the tool's.
pub trait RuleBase: Clone + PartialEq + 'static {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn set_name(&mut self, name: String);
    fn set_id(&mut self, id: String);
}

macro_rules! rule_base {
    ($($rule:ty),*) => {$(
        impl RuleBase for $rule {
            fn id(&self) -> &str {
                &self.id
            }
            fn name(&self) -> &str {
                &self.name
            }
            fn enabled(&self) -> bool {
                self.enabled
            }
            fn set_enabled(&mut self, enabled: bool) {
                self.enabled = enabled;
            }
            fn set_name(&mut self, name: String) {
                self.name = name;
            }
            fn set_id(&mut self, id: String) {
                self.id = id;
            }
        }
    )*};
}

rule_base!(MockRule, RedirectRule, ScriptRule, ExposedPort);

/// Where a tool's rules live in the saved rules, and how a new one starts. Defined once
/// per tool (`specs`).
pub struct RuleToolSpec<T> {
    pub tool: RuleToolView,
    pub list: fn(&Rules) -> &[T],
    pub with_list: fn(&mut Rules, Vec<T>),
    /// The tool's own switch: off, none of its rules applies.
    pub enabled: fn(&Rules) -> bool,
    pub with_enabled: fn(&mut Rules, bool),
    pub create: fn(&AppModel) -> T,
    /// The rule of a flow action's draft, when the draft is this tool's.
    pub draft: fn(&ToolDraft) -> Option<T>,
}

impl<T> Clone for RuleToolSpec<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for RuleToolSpec<T> {}

/// A run of a one-paragraph heading: its text and, when not the text colour, its colour
/// (`<span className="text-muted">`).
#[derive(Clone, Debug)]
pub struct Run {
    pub text: SharedString,
    pub color: Option<Hsla>,
}

impl Run {
    pub fn plain(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            color: None,
        }
    }

    pub fn colored(text: impl Into<SharedString>, color: Hsla) -> Self {
        Self {
            text: text.into(),
            color: Some(color),
        }
    }
}

/// `${n} ${n === 1 ? one : many}`, as each tool's screen writes it.
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
