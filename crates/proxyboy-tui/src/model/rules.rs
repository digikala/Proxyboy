//! What a rule screen keeps, from `crates/proxyboy-app/src/screens/rules/`: the editor's
//! state (`editor.rs`, `useRuleEditor`), the guard's slot (`guard.rs`, `useLeaveGuard`),
//! the counts (`stats.rs`, `useRuleStats` and `useMatchCount`), and what the scaffold's
//! views keep while they are shown (the name field of `Title`, the matcher's fields).
//!
//! What the editor does with this state is `screens/rules/editor.rs`; this file holds
//! data and the questions that need nothing but the data.
//!
//! The app made one `RuleEditor` entity per tool screen while it was shown; here the
//! shown tool's editor is `RulesState::shown`, made when a rule view opens and dropped
//! when it closes. The closures the app parked behind the guard (`Proceed`) are data:
//! `Parked` for the screen's own steps, `Leave` (model/ui.rs) for leaving.

use std::collections::HashMap;
use std::sync::LazyLock;

use proxyboy_core::rules::matcher::{CompiledMatcher, Matcher};
use proxyboy_core::rules::{ExposedPort, MockRule, RedirectRule, ScriptRule};
use proxyboy_core::FlowSummary;

use super::flows::Flows;
use super::ui::{Leave, RuleToolView, ToolRequest};
use crate::widgets::field::{field, Field};
use crate::widgets::select::{select, Select};

/// `RuleBase`: what every tool's rule has. The rest of a rule is the tool's.
pub trait RuleBase: Clone + PartialEq + std::fmt::Debug + 'static {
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

/// The switch in the list applies by itself, so it is no unsaved edit.
pub fn same_but_switch<T: RuleBase>(a: &T, b: &T) -> bool {
    if a.enabled() == b.enabled() {
        return a == b;
    }
    let mut b = b.clone();
    b.set_enabled(a.enabled());
    *a == b
}

// ------------------------------------------------------------------------- the counts

/// How many of a rule's newest flows are kept for its screen.
pub const LAST_FLOWS: usize = 6;

/// `useSteady`'s `ms`: the counts change at most once a second, in ticks of the loop.
pub const STEADY_TICKS: u64 = 1000 / super::TICK_MS;

#[derive(Clone, Debug, Default)]
pub struct RuleStat {
    /// How many captured flows the rule touched. It falls as old flows are dropped from
    /// memory.
    pub count: usize,
    /// The newest of them, newest first.
    pub last: Vec<FlowSummary>,
}

static NONE: LazyLock<RuleStat> = LazyLock::new(RuleStat::default);

/// `RuleStats`: for every rule that touched a captured flow, how many and the newest of
/// them; and the match count of the matcher on screen, remembered until the counts are
/// taken again or the matcher changes.
#[derive(Debug, Default)]
pub struct RuleStats {
    by_rule: HashMap<String, RuleStat>,
    /// The flows captured when the counts were taken, in order.
    taken: Vec<u64>,
    /// Moves each time the counts are taken again.
    pub generation: u64,
    /// The `Flows.version` the counts are of; None until first taken.
    version: Option<u64>,
    taken_at: u64,
    counted: Option<(u64, Matcher, (usize, usize))>,
}

impl RuleStats {
    /// The stat of one rule; none when it touched no captured flow.
    pub fn stat(&self, rule_id: &str) -> &RuleStat {
        self.by_rule.get(rule_id).unwrap_or(&NONE)
    }

    /// Takes the counts again once the flows changed and a second has passed since the
    /// last time; the first time at once. True when they were taken.
    #[must_use]
    pub fn refresh(&mut self, flows: &Flows, now: u64) -> bool {
        match self.version {
            Some(version) if version == flows.version => false,
            Some(_) if now.saturating_sub(self.taken_at) < STEADY_TICKS => false,
            _ => {
                self.take(flows, now);
                true
            }
        }
    }

    fn take(&mut self, flows: &Flows, now: u64) {
        self.by_rule = by_rule(
            flows
                .order
                .iter()
                .rev()
                .filter_map(|id| flows.by_id.get(id)),
        );
        self.taken = flows
            .order
            .iter()
            .copied()
            .filter(|id| flows.by_id.contains_key(id))
            .collect();
        self.version = Some(flows.version);
        self.generation += 1;
        self.taken_at = now;
    }

    /// `useMatchCount`: how many of the flows taken `matcher` takes, as the engine would
    /// decide it, and out of how many.
    pub fn match_count(&mut self, matcher: &Matcher, flows: &Flows) -> (usize, usize) {
        if let Some((generation, of, counted)) = &self.counted {
            if *generation == self.generation && of == matcher {
                return *counted;
            }
        }
        let count = if matcher.url.trim().is_empty() {
            0
        } else {
            let compiled = CompiledMatcher::new(matcher);
            self.taken
                .iter()
                .filter_map(|id| flows.by_id.get(id))
                .filter(|flow| compiled.matches(&flow.method, &flow.url))
                .count()
        };
        let counted = (count, self.taken.len());
        self.counted = Some((self.generation, matcher.clone(), counted));
        counted
    }
}

/// Newest first, so the first few met for a rule are its last ones.
fn by_rule<'a>(newest_first: impl Iterator<Item = &'a FlowSummary>) -> HashMap<String, RuleStat> {
    let mut stats: HashMap<String, RuleStat> = HashMap::new();
    for flow in newest_first {
        for id in &flow.rule_ids {
            let stat = stats.entry(id.clone()).or_default();
            stat.count += 1;
            if stat.last.len() < LAST_FLOWS {
                stat.last.push(flow.clone());
            }
        }
    }
    stats
}

// ------------------------------------------------------------------ focus and the mouse

/// What the unsaved bar was answered with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Save,
    Discard,
    Stay,
}

/// The controls of a rule screen that take the focus, besides the list of rules
/// (`ScreenPart::RuleList`), the tool's own panel (`ScreenPart::RuleEditor`) and the rail
/// (`ScreenPart::RuleRail`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleStop {
    /// The tool's switch in the list's header.
    ToolSwitch,
    /// New in the list's header.
    New,
    /// "New mock" of the screen without a rule.
    EmptyNew,
    /// Save, Discard and Stay of the unsaved bar.
    Unsaved(Choice),
    /// The rule's title, a button that turns into the name field.
    Title,
    Duplicate,
    /// Delete, or Discard for a new rule.
    Remove,
    Save,
    Method,
    Url,
    Mode,
    /// "Include everything below this path".
    Subpaths,
    /// "Test your rule: paste a URL".
    Sample,
    /// A control of the redirect's own panel (WP13).
    Redirect(crate::screens::redirect::RedirectStop),
    /// A control of the script's own panel (WP14).
    Script(crate::screens::script::ScriptStop),
    /// A control of the mock's own panel (WP12).
    Mock(crate::screens::mock::MockStop),
    /// A control of Exposed ports' form or pair panel (WP15).
    Expose(crate::screens::expose::ExposeStop),
}

/// Where a click lands on a rule screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleHit {
    Stop(RuleStop),
    /// A rule's row, by its place in the tool's list; its switch.
    Row(usize),
    RowSwitch(usize),
    /// The row of the rule not saved yet.
    NewRow,
    /// The rows' area, for the wheel.
    List,
    /// A flow of the last flows, by id.
    LastFlow(u64),
    /// The rail, for the wheel and a click.
    Rail,
    /// The tool's own panel.
    Panel,
    /// The editor's column, for the wheel.
    Main,
}

// --------------------------------------------------------------------------- the editor

/// A step of the screen's own that waits for the unsaved edits to be settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parked {
    Select(String),
    Create,
    Duplicate,
}

/// What a save of the draft lets go on once it is saved.
#[derive(Clone, Debug)]
pub enum Then {
    Parked(Parked),
    /// Boxed: a leave to a tool carries its draft.
    Leave(Box<Leave>),
}

/// A save of this editor's under way: the draft's (with the rule sent and what waits for
/// it), or a change of the list (switch, duplicate, delete) with nothing to follow.
#[derive(Clone, Debug)]
pub struct Saving<T> {
    pub tag: u64,
    pub rule: Option<T>,
    pub then: Option<Then>,
}

/// The state behind a tool's screen (`RuleEditor` of the app) and what the scaffold's
/// views keep while it is shown.
#[derive(Debug)]
pub struct RuleEditor<T: RuleBase> {
    pub tool: RuleToolView,
    /// The rule being edited, with its unsaved edits; None when the tool has no rule and
    /// none was started.
    pub draft: Option<T>,
    /// The draft has never been saved.
    pub is_new: bool,
    /// Whether a first rule has been shown.
    pub opened: bool,
    /// Something beyond the rule (a mock's file, WP12) differs from what is saved.
    pub extra_dirty: bool,
    /// The saved rule the draft was last compared with.
    pub seen_saved: Option<T>,
    /// The rule last remembered in `Ui.tool_selection`.
    pub remembered: Option<Option<String>>,
    /// Whether this editor holds the `Ui` leave guard (while dirty).
    pub held: bool,
    /// A step of the screen's own waiting for the unsaved bar.
    pub parked: Option<Parked>,
    /// Whether a leave was parked in `Ui` at the last sync.
    pub saw_leave: bool,
    /// Saves of this editor's own under way.
    pub saving: Vec<Saving<T>>,
    /// Saves under way, and failed saves whose rules are being read back: while there
    /// are any, a change of the saved rule is this editor's own, not one made elsewhere.
    pub writing: usize,
    /// Failed saves waiting for the rules read back.
    pub rolling_back: usize,
    /// The rules read back have arrived: `rolling_back` ends after the next sync.
    pub rolled_back: bool,
    /// The request the screen was opened with, for the tool's own panel (WP12–WP15).
    pub request: Option<ToolRequest>,
    /// Moves each time another rule is shown, or the same one as saved (`onShow`): the
    /// tool's panel resets what `extra_dirty` covers.
    pub shown: u64,
    /// The rule whose name is being edited, and the field.
    pub renaming: Option<String>,
    pub name: Field,
    pub url: Field,
    pub sample: Field,
    pub method: Select,
    pub mode: Select,
    /// The editor's column, scrolled by rows.
    pub scroll: u16,
    /// The first row of the list on screen.
    pub list_offset: usize,
    /// Bring the rule shown into the list's view at the next draw (another was shown);
    /// the wheel scrolls freely otherwise.
    pub list_reveal: bool,
    /// The flow of the last flows the keyboard is on.
    pub rail_cursor: usize,
    /// Whether the unsaved bar was shown at the last sync.
    pub bar_shown: bool,
    /// The redirect's own panel (WP13).
    pub redirect: crate::screens::redirect::RedirectPanel,
    /// The script's own panel (WP14): the editor and the console of the rule shown.
    pub script: crate::screens::script::ScriptPanel,
    /// The mock's own panel (WP12): the file, the target, the delay.
    pub mock: crate::screens::mock::MockPanel,
    /// Exposed ports' form and pair panel (WP15).
    pub expose: crate::screens::expose::ExposeState,
}

impl<T: RuleBase> RuleEditor<T> {
    pub fn new(tool: RuleToolView) -> Self {
        RuleEditor {
            tool,
            draft: None,
            is_new: false,
            opened: false,
            extra_dirty: false,
            seen_saved: None,
            remembered: None,
            held: false,
            parked: None,
            saw_leave: false,
            saving: Vec::new(),
            writing: 0,
            rolling_back: 0,
            rolled_back: false,
            request: None,
            shown: 0,
            renaming: None,
            name: field("").placeholder("A name, or empty to show what it matches"),
            url: field("URL").placeholder("https://api.example.com/v1/users*"),
            sample: field("").placeholder("Test your rule: paste a URL"),
            method: select(Vec::new(), ""),
            mode: select(Vec::new(), ""),
            scroll: 0,
            list_offset: 0,
            list_reveal: true,
            rail_cursor: 0,
            bar_shown: false,
            redirect: Default::default(),
            script: Default::default(),
            mock: Default::default(),
            expose: Default::default(),
        }
    }

    /// The draft as it is saved; None for a new one, or one deleted elsewhere.
    pub fn saved(&self, list: &[T]) -> Option<T> {
        let draft = self.draft.as_ref().filter(|_| !self.is_new)?;
        list.iter().find(|rule| rule.id() == draft.id()).cloned()
    }

    pub fn dirty_against(&self, saved: Option<&T>) -> bool {
        let Some(draft) = &self.draft else {
            return false;
        };
        self.is_new || saved.is_none_or(|saved| !same_but_switch(draft, saved)) || self.extra_dirty
    }

    /// The draft, or what `extra_dirty` covers, differs from what is saved.
    pub fn dirty(&self, list: &[T]) -> bool {
        self.dirty_against(self.saved(list).as_ref())
    }

    /// Something waits for the unsaved edits to be settled: the unsaved bar shows.
    pub fn pending(&self, leave_parked: bool) -> bool {
        self.parked.is_some() || leave_parked
    }

    /// The id of the saved rule shown, for the list's selection.
    pub fn selected(&self) -> Option<&str> {
        self.draft
            .as_ref()
            .filter(|_| !self.is_new)
            .map(|draft| draft.id())
    }
}

/// The editor of the tool on screen.
#[derive(Debug)]
pub enum Shown {
    Mock(RuleEditor<MockRule>),
    Redirect(RuleEditor<RedirectRule>),
    Script(RuleEditor<ScriptRule>),
    Expose(RuleEditor<ExposedPort>),
}

impl Shown {
    pub fn new(tool: RuleToolView) -> Self {
        match tool {
            RuleToolView::Mock => Shown::Mock(RuleEditor::new(tool)),
            RuleToolView::Redirect => Shown::Redirect(RuleEditor::new(tool)),
            RuleToolView::Script => Shown::Script(RuleEditor::new(tool)),
            RuleToolView::Expose => Shown::Expose(RuleEditor::new(tool)),
        }
    }

    pub fn tool(&self) -> RuleToolView {
        match self {
            Shown::Mock(e) => e.tool,
            Shown::Redirect(e) => e.tool,
            Shown::Script(e) => e.tool,
            Shown::Expose(e) => e.tool,
        }
    }
}

/// The rule screens' part of the model.
#[derive(Debug, Default)]
pub struct RulesState {
    /// The editor of the rule view on screen; None on any other view.
    pub shown: Option<Shown>,
    pub stats: RuleStats,
    /// The tag of the next save (`HostRequest::SaveRulesTagged`).
    pub next_tag: u64,
}

impl RulesState {
    pub fn tag(&mut self) -> u64 {
        self.next_tag += 1;
        self.next_tag
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow;
    use proxyboy_core::flow::FlowEvent;

    fn redirect(id: &str) -> RedirectRule {
        let mut rule = proxyboy_logic::drafts::new_redirect_rule(id.into());
        rule.matcher.url = "api.test/*".into();
        rule.to_host = "localhost".into();
        rule
    }

    #[test]
    fn the_switch_is_no_unsaved_edit() {
        let a = redirect("a");
        let mut b = a.clone();
        b.enabled = false;
        assert!(same_but_switch(&a, &b));
        b.to_host = "elsewhere".into();
        assert!(!same_but_switch(&a, &b));
    }

    #[test]
    fn a_new_draft_is_dirty_and_a_saved_one_only_with_edits() {
        let saved = vec![redirect("a")];
        let mut editor = RuleEditor::new(RuleToolView::Redirect);
        assert!(!editor.dirty(&saved));
        editor.draft = Some(redirect("a"));
        assert!(!editor.dirty(&saved));
        editor.draft.as_mut().unwrap().enabled = false;
        assert!(!editor.dirty(&saved));
        editor.draft.as_mut().unwrap().to_path = "/v2".into();
        assert!(editor.dirty(&saved));
        editor.draft = Some(redirect("b"));
        editor.is_new = true;
        assert!(editor.dirty(&saved));
        assert_eq!(editor.selected(), None);
    }

    #[test]
    fn the_counts_follow_the_flows_once_a_second() {
        let mut flows = Flows::default();
        let mut tagged = flow(1, "a.test", "http", Some(200));
        tagged.rule_ids = vec!["m1".into()];
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![tagged.clone()],
        }]);
        let mut stats = RuleStats::default();
        assert!(stats.refresh(&flows, 0));
        assert_eq!(stats.stat("m1").count, 1);
        assert_eq!(stats.stat("none").count, 0);
        tagged.id = 2;
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![tagged],
        }]);
        assert!(!stats.refresh(&flows, 3));
        assert!(stats.refresh(&flows, STEADY_TICKS));
        assert_eq!(stats.stat("m1").count, 2);
        assert_eq!(stats.stat("m1").last[0].id, 2);

        let mut matcher = proxyboy_logic::drafts::empty_matcher();
        assert_eq!(stats.match_count(&matcher, &flows), (0, 2));
        matcher.url = "a.test/*".into();
        assert_eq!(stats.match_count(&matcher, &flows).1, 2);
    }
}
