//! What is derived from the stores, ported from `crates/proxyboy-app/src/model/derived.rs`
//! (derived.ts): the flows that pass the current filters (`useVisibleFlows`) and the deep
//! search (`useDeepSearch`), which keeps `Ui.deep_matches` in step with the text filter
//! when it targets headers or bodies.
//!
//! The app's `DeepSearch` was an entity with timers on gpui's executor. Here it is a
//! struct the `Model` runs on the tick: `refresh` after every message, `due` to learn
//! what to send to the host, `answer` when the host replies. The typing pause and the
//! refresh interval are counted in ticks.

use std::collections::HashSet;
use std::rc::Rc;

use proxyboy_core::flow::SearchScope;

use super::flows::Flows;
use super::ui::{active_text_filter, Ui};
use super::TICK_MS;
use proxyboy_logic::filters::{build_predicate, FilterState};

/// Ids of the flows that pass the current filters, in arrival order.
pub fn visible_flows(flows: &Flows, ui: &Ui) -> Vec<u64> {
    let filter = FilterState {
        text: active_text_filter(&ui.filter, ui.find_open),
        ..ui.filter.clone()
    };
    let pinned: HashSet<String> = ui.pinned_hosts.iter().cloned().collect();
    let matches = build_predicate(&filter, &pinned, ui.deep_matches.as_ref());
    flows
        .order
        .iter()
        .filter(|id| flows.by_id.get(id).is_some_and(&matches))
        .copied()
        .collect()
}

/// `useVisibleFlows`' `useMemo`: `flows.version` stands in for the store's contents and
/// `ui.filter_version` for the filter, the find row, the pins and the deep matches.
#[derive(Default)]
pub struct VisibleFlows {
    key: Option<(u64, u64)>,
    ids: Rc<Vec<u64>>,
}

impl VisibleFlows {
    /// Brings the list up to date; true when it was recomputed.
    pub fn refresh(&mut self, flows: &Flows, ui: &Ui) -> bool {
        let key = (flows.version, ui.filter_version);
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.ids = Rc::new(visible_flows(flows, ui));
        true
    }

    pub fn ids(&self) -> &Rc<Vec<u64>> {
        &self.ids
    }
}

/// How long typing must pause before a full-text search is sent (250 ms, rounded up to
/// whole ticks).
const TYPING_DELAY: u64 = 250_u64.div_ceil(TICK_MS);
/// While traffic keeps arriving, results are refreshed at most this often (1 s).
const REFRESH_INTERVAL: u64 = 1000 / TICK_MS;
/// The shortest wait before a refresh of the same search (100 ms).
const MIN_REFRESH_DELAY: u64 = 100_u64.div_ceil(TICK_MS);

/// The engine's scope and the trimmed text.
pub type Query = (SearchScope, String);

/// What the deep search looks for: the engine's scope and the trimmed text, or None while
/// the text filter is off, empty or on a field of the table.
pub fn deep_query(ui: &Ui) -> Option<Query> {
    let text = active_text_filter(&ui.filter, ui.find_open);
    let query = text.text.trim();
    if !text.enabled || query.is_empty() {
        return None;
    }
    text.field.deep().map(|scope| (scope, query.to_string()))
}

/// `useDeepSearch`, on the loop's clock.
#[derive(Default)]
pub struct DeepSearch {
    /// The effect's dependencies (`[scope, query, version]`) it last ran for.
    deps: Option<(Option<Query>, u64)>,
    /// `lastRun`: what was last sent and at which tick.
    last_run: Option<(Query, u64)>,
    /// The search to send and the tick to send it at. Replacing it is the effect's
    /// cleanup (`cancelled = true`).
    pending: Option<(Query, u64)>,
    /// What was sent and not answered yet; an answer to anything else is for a search
    /// nobody wants any more.
    in_flight: Option<Query>,
}

impl DeepSearch {
    /// The effect body, run after every message: the scope, the text or the flows may
    /// have moved. True when the screen changed (the spinner, the matches dropped).
    #[must_use]
    pub fn refresh(&mut self, ui: &mut Ui, flows: &Flows, now: u64) -> bool {
        let query = deep_query(ui);
        let deps = (query.clone(), flows.version);
        if self.deps.as_ref() == Some(&deps) {
            return false;
        }
        self.deps = Some(deps);
        self.pending = None;
        self.in_flight = None;

        let Some(key) = query else {
            if ui.deep_matches.is_some() || ui.deep_searching {
                return ui.set_deep_search(None, false);
            }
            return false;
        };
        let last = self.last_run.as_ref().filter(|(last, _)| *last == key);
        // New text: wait for a pause in typing. Same text, new traffic: refresh, but not
        // on every batch, and never starve because batches keep coming.
        let delay = match last {
            None => TYPING_DELAY,
            Some((_, at)) => REFRESH_INTERVAL
                .saturating_sub(now.saturating_sub(*at))
                .max(MIN_REFRESH_DELAY),
        };
        let mut dirty = false;
        if last.is_none() {
            let matches = ui.deep_matches.take();
            dirty |= ui.set_deep_search(matches, true);
        }
        self.pending = Some((key, now + delay));
        dirty
    }

    /// The search whose wait is over at `now`, to be sent to the host; None otherwise.
    pub fn due(&mut self, now: u64) -> Option<Query> {
        let (_, at) = self.pending.as_ref()?;
        if *at > now {
            return None;
        }
        let (key, _) = self.pending.take()?;
        self.last_run = Some((key.clone(), now));
        self.in_flight = Some(key.clone());
        Some(key)
    }

    /// The host's answer to `query`. Dropped when it is not the search in flight.
    #[must_use]
    pub fn answer(
        &mut self,
        query: &Query,
        result: Result<Vec<u64>, String>,
        ui: &mut Ui,
        now: u64,
    ) -> bool {
        if self.in_flight.as_ref() != Some(query) {
            return false;
        }
        self.in_flight = None;
        match result {
            Ok(ids) => ui.set_deep_search(Some(ids.into_iter().collect()), false),
            Err(error) => {
                let _ = ui.set_deep_search(Some(HashSet::new()), false);
                ui.show_toast(format!("Search failed: {error}"), now)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flows::test_data::flow as any_flow;
    use crate::prefs::Prefs;
    use proxyboy_core::flow::{FlowEvent, FlowSummary};
    use proxyboy_logic::filters::{ProtocolFilter, Scope, TextField};

    fn flow(id: u64, host: &str, scheme: &str) -> FlowSummary {
        any_flow(id, host, scheme, Some(200))
    }

    fn flows() -> Flows {
        let mut flows = Flows::default();
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![
                flow(1, "a.test", "http"),
                flow(2, "b.test", "https"),
                flow(4, "a.test", "https"),
            ],
        }]);
        flows
    }

    fn ui() -> Ui {
        Ui::new(&Prefs::unavailable())
    }

    #[test]
    fn visible_flows_keep_arrival_order_and_follow_the_filters() {
        let mut ui = ui();
        let flows = flows();
        assert_eq!(visible_flows(&flows, &ui), [1, 2, 4]);
        assert!(ui.set_protocol(ProtocolFilter::Https));
        assert_eq!(visible_flows(&flows, &ui), [2, 4]);
        assert!(ui.set_protocol(ProtocolFilter::All));
        assert!(ui.set_scope(Scope {
            host: Some("a.test".into()),
            ..Scope::default()
        }));
        assert_eq!(visible_flows(&flows, &ui), [1, 4]);
    }

    #[test]
    fn the_text_filter_applies_only_while_the_find_row_is_open() {
        let mut ui = ui();
        let flows = flows();
        assert!(ui.set_text_filter(|text| {
            text.field = TextField::Host;
            text.text = "b.test".into();
        }));
        assert_eq!(visible_flows(&flows, &ui), [1, 2, 4]);
        assert!(ui.set_find_open(true));
        assert_eq!(visible_flows(&flows, &ui), [2]);
    }

    #[test]
    fn pinned_only_shows_the_pinned_hosts() {
        let mut ui = ui();
        let mut prefs = Prefs::unavailable();
        let flows = flows();
        assert!(ui.toggle_pinned("b.test", &mut prefs));
        assert!(ui.set_scope(Scope {
            pinned_only: true,
            ..Scope::default()
        }));
        assert_eq!(visible_flows(&flows, &ui), [2]);
    }

    #[test]
    fn the_memo_recomputes_only_when_flows_or_filters_moved() {
        let mut ui = ui();
        let mut flows = flows();
        let mut memo = VisibleFlows::default();
        assert!(memo.refresh(&flows, &ui));
        assert!(!memo.refresh(&flows, &ui));
        let _ = flows.apply(vec![FlowEvent::Removed { ids: vec![2] }]);
        assert!(memo.refresh(&flows, &ui));
        assert_eq!(**memo.ids(), [1, 4]);
        assert!(ui.set_protocol(ProtocolFilter::Http));
        assert!(memo.refresh(&flows, &ui));
        assert_eq!(**memo.ids(), [1]);
    }

    fn search_body(ui: &mut Ui, text: &str) {
        assert!(ui.set_find_open(true));
        assert!(ui.set_text_filter(|filter| {
            filter.field = TextField::ResponseBody;
            filter.text = text.into();
        }));
    }

    /// The ticks from `from` to `to`, sending whatever comes due.
    fn run(deep: &mut DeepSearch, from: u64, to: u64) -> Vec<Query> {
        (from..=to).filter_map(|now| deep.due(now)).collect()
    }

    #[test]
    fn a_deep_search_waits_for_a_pause_in_typing() {
        let mut ui = ui();
        let mut flows = flows();
        let mut deep = DeepSearch::default();
        search_body(&mut ui, "  token ");
        assert!(deep.refresh(&mut ui, &flows, 0));
        assert!(ui.deep_searching);
        assert_eq!(ui.deep_matches, None);
        assert!(run(&mut deep, 0, 2).is_empty());
        let sent = run(&mut deep, 3, 3);
        assert_eq!(sent, [(SearchScope::ResponseBody, "token".to_string())]);
        assert!(deep.answer(&sent[0], Ok(vec![2]), &mut ui, 3));
        assert!(!ui.deep_searching);
        assert_eq!(ui.deep_matches, Some(HashSet::from([2])));
        assert_eq!(visible_flows(&flows, &ui), [2]);

        // New traffic refreshes the same search without the typing pause or the spinner.
        let _ = flows.apply(vec![FlowEvent::Upsert {
            flows: vec![flow(5, "c.test", "http")],
        }]);
        assert!(!deep.refresh(&mut ui, &flows, 3));
        assert!(!ui.deep_searching);
        assert!(run(&mut deep, 3, 12).is_empty());
        assert_eq!(run(&mut deep, 13, 13).len(), 1);
        // Nothing moved: nothing to do.
        assert!(!deep.refresh(&mut ui, &flows, 14));
    }

    #[test]
    fn a_table_field_or_a_closed_row_drops_the_deep_matches() {
        let mut ui = ui();
        let flows = flows();
        let mut deep = DeepSearch::default();
        search_body(&mut ui, "token");
        let _ = deep.refresh(&mut ui, &flows, 0);
        let sent = run(&mut deep, 0, 3);
        assert_eq!(sent.len(), 1);
        assert!(deep.answer(&sent[0], Ok(vec![1]), &mut ui, 3));
        assert!(ui.deep_matches.is_some());
        assert!(ui.close_find());
        assert!(deep.refresh(&mut ui, &flows, 3));
        assert_eq!(ui.deep_matches, None);
        assert!(!ui.deep_searching);
        // Typing then closing before the pause is over sends nothing.
        assert!(ui.set_find_open(true));
        assert!(ui.set_text_filter(|filter| filter.text = "other".into()));
        let _ = deep.refresh(&mut ui, &flows, 3);
        assert!(ui.deep_searching);
        assert!(ui.set_text_filter(|filter| filter.field = TextField::Host));
        let _ = deep.refresh(&mut ui, &flows, 3);
        assert!(run(&mut deep, 3, 8).is_empty());
        assert!(!ui.deep_searching);
    }

    #[test]
    fn a_failed_search_finds_nothing_and_says_why() {
        let mut ui = ui();
        let flows = flows();
        let mut deep = DeepSearch::default();
        search_body(&mut ui, "token");
        let _ = deep.refresh(&mut ui, &flows, 0);
        let sent = run(&mut deep, 0, 3);
        assert!(deep.answer(&sent[0], Err("the engine stopped".into()), &mut ui, 3));
        assert_eq!(ui.deep_matches, Some(HashSet::new()));
        assert_eq!(
            ui.toast.as_ref().map(|t| t.text.as_str()),
            Some("Search failed: the engine stopped")
        );
    }

    #[test]
    fn an_answer_to_an_old_search_is_dropped() {
        let mut ui = ui();
        let flows = flows();
        let mut deep = DeepSearch::default();
        search_body(&mut ui, "token");
        let _ = deep.refresh(&mut ui, &flows, 0);
        let sent = run(&mut deep, 0, 3);
        // The text moved on before the answer came.
        assert!(ui.set_text_filter(|filter| filter.text = "tokens".into()));
        let _ = deep.refresh(&mut ui, &flows, 4);
        assert!(!deep.answer(&sent[0], Ok(vec![1]), &mut ui, 4));
        assert_eq!(ui.deep_matches, None);
        assert!(ui.deep_searching);
    }
}
