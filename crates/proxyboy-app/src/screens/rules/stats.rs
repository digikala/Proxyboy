//! `useRuleStats` and `useMatchCount` of `src/features/rules/useRuleStats.ts`: for every
//! rule that touched a captured flow, how many it touched and the newest of them; and how
//! many of the captured flows a matcher takes. Exact, because flows record the rules that
//! acted on them (`rule_ids`).
//!
//! The counts follow the flows about once a second (`useSteadyFlows`): a count on a
//! rule's screen need not follow every batch.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui::{Context, Entity, Subscription, Task};
use proxyboy_core::rules::matcher::{CompiledMatcher, Matcher};
use proxyboy_core::FlowSummary;

use crate::model::flows::Flows;

/// How many of a rule's newest flows are kept for its screen.
pub const LAST_FLOWS: usize = 6;

/// `useSteady`'s `ms`: the counts change at most this often.
pub const STEADY: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug, Default)]
pub struct RuleStat {
    /// How many captured flows the rule touched. It falls as old flows are dropped from
    /// memory.
    pub count: usize,
    /// The newest of them, newest first.
    pub last: Vec<FlowSummary>,
}

static NONE: LazyLock<RuleStat> = LazyLock::new(RuleStat::default);

pub struct RuleStats {
    flows: Entity<Flows>,
    by_rule: HashMap<String, RuleStat>,
    /// The flows captured when the counts were taken, in order: a match count is of these,
    /// so it and its total are of one moment.
    taken: Vec<u64>,
    /// Moves each time the counts are taken again; a match count is remembered for it.
    generation: u64,
    /// The `Flows.version` the counts are of.
    version: u64,
    taken_at: Option<Instant>,
    timer: Option<Task<()>>,
    _subscription: Subscription,
}

impl RuleStats {
    pub fn new(flows: Entity<Flows>, cx: &mut Context<Self>) -> Self {
        let _subscription = cx.observe(&flows, |this, _, cx| this.flows_changed(cx));
        let mut this = Self {
            flows,
            by_rule: HashMap::new(),
            taken: Vec::new(),
            generation: 0,
            version: 0,
            taken_at: None,
            timer: None,
            _subscription,
        };
        // `useState(value)`: the first counts are of the flows as they are.
        this.take(cx);
        this
    }

    /// The stat of one rule; none when it touched no captured flow.
    pub fn stat(&self, rule_id: &str) -> &RuleStat {
        self.by_rule.get(rule_id).unwrap_or(&NONE)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The flows changed: passed on at most once per `STEADY`, the last change always.
    fn flows_changed(&mut self, cx: &mut Context<Self>) {
        if self.timer.is_some() || self.flows.read(cx).version == self.version {
            return;
        }
        let now = cx.background_executor().now();
        let wait = self
            .taken_at
            .map_or(Duration::ZERO, |at| STEADY.saturating_sub(now - at));
        if wait.is_zero() {
            self.take(cx);
            return;
        }
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.timer = None;
                this.take(cx);
            });
        }));
    }

    fn take(&mut self, cx: &mut Context<Self>) {
        let flows = self.flows.read(cx);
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
        self.version = flows.version;
        self.generation += 1;
        self.taken_at = Some(cx.background_executor().now());
        cx.notify();
    }

    /// `useMatchCount`: how many of the captured flows `matcher` takes, as the engine would
    /// decide it (its own compiled matcher), and out of how many: both of the flows as they
    /// were when the counts were taken. (A flow dropped from memory since then no longer
    /// counts; a method and URL never change.)
    pub fn match_count(&self, matcher: &Matcher, cx: &gpui::App) -> (usize, usize) {
        let flows = self.flows.read(cx);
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
        (count, self.taken.len())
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};
    use proxyboy_core::flow::{FlowEvent, FlowSource, FlowState};

    pub fn flow(id: u64, method: &str, url: &str, rules: &[&str]) -> FlowSummary {
        FlowSummary {
            id,
            method: method.into(),
            url: url.into(),
            scheme: "https".into(),
            host: "api.test".into(),
            path: "/".into(),
            client: "app".into(),
            client_addr: "127.0.0.1:1".into(),
            status: Some(200),
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: Some(5),
            request_size: 0,
            response_size: Some(0),
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: rules.iter().map(|id| id.to_string()).collect(),
            is_websocket: false,
            error: None,
        }
    }

    #[test]
    fn a_rule_counts_its_flows_and_keeps_the_newest_six() {
        let flows: Vec<FlowSummary> = (1..=8)
            .map(|id| {
                flow(
                    id,
                    "GET",
                    "https://api.test/",
                    if id == 3 { &["b"] } else { &["a"] },
                )
            })
            .collect();
        let stats = by_rule(flows.iter().rev());
        assert_eq!(stats["a"].count, 7);
        assert_eq!(
            stats["a"].last.iter().map(|f| f.id).collect::<Vec<_>>(),
            [8, 7, 6, 5, 4, 2]
        );
        assert_eq!(stats["b"].count, 1);
        assert!(!stats.contains_key("c"));
    }

    #[gpui::test]
    fn counts_follow_the_flows_at_most_once_a_second(cx: &mut TestAppContext) {
        let flows = cx.new(|_| Flows::default());
        let stats = cx.new(|cx| RuleStats::new(flows.clone(), cx));
        let add = |id: u64, cx: &mut TestAppContext| {
            flows.update(cx, |flows, cx| {
                flows.apply(vec![FlowEvent::Upsert {
                    flows: vec![flow(id, "GET", "https://api.test/v1/home", &["a"])],
                }]);
                cx.notify();
            })
        };
        let count = |cx: &mut TestAppContext| stats.read_with(cx, |s, _| s.stat("a").count);
        // Taken at once on the first change, then not again within the second.
        cx.executor().advance_clock(STEADY);
        add(1, cx);
        cx.run_until_parked();
        assert_eq!(count(cx), 1);
        add(2, cx);
        cx.executor().advance_clock(Duration::from_millis(500));
        assert_eq!(count(cx), 1);
        add(3, cx);
        cx.executor().advance_clock(Duration::from_millis(500));
        assert_eq!(count(cx), 3);
    }

    #[gpui::test]
    fn a_matcher_counts_what_the_engine_would_take(cx: &mut TestAppContext) {
        let flows = cx.new(|_| Flows::default());
        flows.update(cx, |flows, _| {
            flows.apply(vec![FlowEvent::Upsert {
                flows: vec![
                    flow(1, "GET", "https://api.test/v1/home", &[]),
                    flow(2, "POST", "https://api.test/v1/cart", &[]),
                    flow(3, "GET", "https://cdn.test/a.js", &[]),
                ],
            }])
        });
        let stats = cx.new(|cx| RuleStats::new(flows.clone(), cx));
        let count = |url: &str, method: &str, cx: &mut TestAppContext| {
            let matcher = Matcher {
                url: url.into(),
                method: method.into(),
                ..proxyboy_logic::drafts::empty_matcher()
            };
            stats.read_with(cx, |stats, cx| stats.match_count(&matcher, cx))
        };
        assert_eq!(count("api.test/v1/*", "ANY", cx), (2, 3));
        assert_eq!(count(" api.test/v1/* ", "post", cx), (1, 3));
        assert_eq!(count("", "ANY", cx), (0, 3));
        assert_eq!(count("[", "ANY", cx), (0, 3));
        // A flow that arrives within the second waits for the next counts, in both
        // numbers.
        flows.update(cx, |flows, cx| {
            flows.apply(vec![FlowEvent::Upsert {
                flows: vec![flow(4, "GET", "https://api.test/v1/more", &[])],
            }]);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(count("api.test/v1/*", "ANY", cx), (2, 3));
        cx.executor().advance_clock(STEADY);
        assert_eq!(count("api.test/v1/*", "ANY", cx), (3, 4));
    }
}
