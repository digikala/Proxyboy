//! The command bar's state, from the fields of `CommandBar` in
//! `crates/reroute-app/src/views/command_bar.rs`, and the commands that wait for the
//! host: the continuations of the `cx.spawn` blocks of `crates/reroute-app/src/commands.rs`
//! (`src/commands.rs` sends the request and parks what follows here; the answer runs it).
//!
//! The bar is made when it opens and dropped when it closes, so it starts empty each
//! time, as the app's frame makes a new `CommandBar` entity. The app keeps no history of
//! the lines run (neither does the React bar), so neither does this.

use reroute_core::rules::MockRule;
use reroute_core::FlowSummary;
use reroute_logic::suggest::{KeySuggestion, UrlSuggestion};
use reroute_logic::tools::RuleTool;
use tui_input::Input;

use super::flows::Flows;

/// Traffic keeps arriving while the bar is open; what it suggests need not follow every
/// batch (`useSteady(version, 1000)`): one second, in ticks of the loop.
pub const STEADY_TICKS: u64 = 1000 / super::TICK_MS;

/// The bar while it is open.
#[derive(Clone, Debug, Default)]
pub struct Bar {
    /// The whole line, verb included, with arrows as the parser writes them.
    pub input: String,
    /// The field: what follows the verb's tag, with the cursor.
    pub field: Input,
    pub highlight: usize,
    /// Whether Up or Down chose the highlighted row. Until then Enter takes the line as
    /// typed.
    pub moved: bool,
    /// The suggestion the URL in the line came from: it stands for one method.
    pub picked: Option<(String, String)>,
    /// The flows the suggestions are worked out from, taken at most once a second.
    pub steady: Vec<FlowSummary>,
    pub steady_version: u64,
    pub steady_gen: u64,
    pub taken_at: u64,
    pub suggestions: Option<(String, u64, Vec<UrlSuggestion>)>,
    pub counted: Option<(String, Option<String>, u64, usize)>,
    /// The script store's keys for what is typed after `store`, and the version of the
    /// store's list they were found in (`StoreState::version`).
    pub key_suggestions: Option<(String, u64, Vec<KeySuggestion>)>,
    /// The first row of the list on screen.
    pub scroll: usize,
}

impl Bar {
    pub fn new(flows: &Flows, now: u64) -> Self {
        let mut bar = Bar::default();
        bar.take_flows(flows, now);
        bar
    }

    fn take_flows(&mut self, flows: &Flows, now: u64) {
        self.steady = flows
            .order
            .iter()
            .filter_map(|id| flows.by_id.get(id).cloned())
            .collect();
        self.steady_version = flows.version;
        self.steady_gen += 1;
        self.taken_at = now;
    }

    /// Takes the flows again once they changed and a second has passed since the last
    /// time (`flows_changed`). True when the list may have changed.
    #[must_use]
    pub fn steady(&mut self, flows: &Flows, now: u64) -> bool {
        if flows.version == self.steady_version || now.saturating_sub(self.taken_at) < STEADY_TICKS
        {
            return false;
        }
        self.take_flows(flows, now);
        true
    }
}

/// What a command waits for from the host, and what it does with the answer.
#[derive(Clone, Debug)]
pub enum Waiting {
    /// `mock <url>`: the detail of the newest flow that matches, to save its answer.
    MockDetail { flow: u64, rule: MockRule },
    /// `mock <url>`: the editor-managed file being written. `from` is what the toast
    /// says the mock answers with.
    MockFile { rule: MockRule, from: String },
    /// `mock <url> → <path>`: the path read, to tell a file from a folder.
    MockPath { path: String, rule: MockRule },
    /// A rule saved first in its list (`add_and_open`): once saved, its tool opens at it
    /// and the toast says what now happens.
    Saved {
        tool: RuleTool,
        id: String,
        message: String,
        /// The save's tag (`HostRequest::SaveRulesTagged`).
        tag: u64,
    },
    /// `skip <host>`: the settings saved.
    Skipped { name: String },
    /// `delegate`: the endpoint's status read first, when it was not yet.
    DelegateLoad { on: bool },
    /// `delegate`: the preferences saved.
    DelegateSave { on: bool },
}

#[derive(Clone, Debug, Default)]
pub struct CommandState {
    /// The bar, while `Ui::command_open`.
    pub bar: Option<Bar>,
    /// Commands waiting for the host, oldest first.
    pub waiting: Vec<Waiting>,
}

impl CommandState {
    /// Takes the first waiting command that `pick` says is answered.
    pub fn take(&mut self, pick: impl Fn(&Waiting) -> bool) -> Option<Waiting> {
        let at = self.waiting.iter().position(pick)?;
        Some(self.waiting.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use reroute_core::flow::FlowEvent;

    #[test]
    fn the_flows_are_taken_again_at_most_once_a_second() {
        let mut flows = Flows::default();
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![flow(1, "a.test", "http", Some(200))],
        }]);
        let mut bar = Bar::new(&flows, 0);
        assert_eq!(bar.steady.len(), 1);
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![flow(2, "b.test", "http", Some(200))],
        }]);
        assert!(!bar.steady(&flows, STEADY_TICKS - 1));
        assert_eq!(bar.steady.len(), 1);
        assert!(bar.steady(&flows, STEADY_TICKS));
        assert_eq!(bar.steady.len(), 2);
        assert_eq!(bar.steady_gen, 2);
        assert!(!bar.steady(&flows, STEADY_TICKS * 3));
    }
}
