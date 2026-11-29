//! What is derived from the stores, from `src/store/derived.ts`: the flows that pass the
//! current filters (`useVisibleFlows`). Not an entity (ARCHITECTURE.md §4): the flow
//! table owns the memo and recomputes it only when the flows or the filters moved.
//!
//! The deep search (`useDeepSearch`) is `DeepSearch`, an entity the find row keeps for
//! the window's life (React calls the hook once, near the root). It writes
//! `Ui.deep_matches`, which moves `Ui.filter_version` and so reaches this memo.

use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::future::LocalBoxFuture;
use gpui::{App, Context, Entity, Subscription, Task};
use proxyboy_core::flow::SearchScope;

use crate::bridge;
use crate::model::flows::Flows;
use crate::model::ui::{active_text_filter, Ui};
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

/// How long typing must pause before a full-text search is sent.
const TYPING_DELAY: Duration = Duration::from_millis(250);
/// While traffic keeps arriving, results are refreshed at most this often.
const REFRESH_INTERVAL: Duration = Duration::from_millis(1000);
/// The shortest wait before a refresh of the same search.
const MIN_REFRESH_DELAY: Duration = Duration::from_millis(100);

/// What the deep search looks for: the engine's scope and the trimmed text, or None while
/// the text filter is off, empty or on a field of the table.
pub fn deep_query(ui: &Ui) -> Option<(SearchScope, String)> {
    let text = active_text_filter(&ui.filter, ui.find_open);
    let query = text.text.trim();
    if !text.enabled || query.is_empty() {
        return None;
    }
    text.field.deep().map(|scope| (scope, query.to_string()))
}

/// The engine's full-text search (`searchFlows`); a test hands in its own.
pub type Search = Rc<dyn Fn(String, SearchScope, &App) -> LocalBoxFuture<'static, SearchResult>>;
pub type SearchResult = Result<Vec<u64>, String>;

/// `useDeepSearch`: keeps `Ui.deep_matches` in step with the text filter when it targets
/// headers or bodies.
pub struct DeepSearch {
    ui: Entity<Ui>,
    flows: Entity<Flows>,
    search: Search,
    /// The effect's dependencies (`[scope, query, version]`) it last ran for.
    deps: Option<(Option<(SearchScope, String)>, u64)>,
    /// `lastRun`: what was last sent and when.
    last_run: Option<((SearchScope, String), Instant)>,
    /// The pending search; dropping it is the effect's cleanup (`cancelled = true`).
    pending: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl DeepSearch {
    pub fn new(ui: Entity<Ui>, flows: Entity<Flows>, cx: &mut Context<Self>) -> Self {
        let search: Search =
            Rc::new(|query, scope, cx| Box::pin(bridge::host(cx).search_flows(query, scope)));
        Self::with_search(ui, flows, search, cx)
    }

    pub fn with_search(
        ui: Entity<Ui>,
        flows: Entity<Flows>,
        search: Search,
        cx: &mut Context<Self>,
    ) -> Self {
        let _subscriptions = [
            cx.observe(&ui, |this, _, cx| this.refresh(cx)),
            cx.observe(&flows, |this, _, cx| this.refresh(cx)),
        ];
        let mut this = Self {
            ui,
            flows,
            search,
            deps: None,
            last_run: None,
            pending: None,
            _subscriptions,
        };
        this.refresh(cx);
        this
    }

    /// The effect body, run when the scope, the text or the flows moved.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = deep_query(self.ui.read(cx));
        let deps = (query.clone(), self.flows.read(cx).version);
        if self.deps.as_ref() == Some(&deps) {
            return;
        }
        self.deps = Some(deps);
        self.pending = None;

        let Some(key) = query else {
            let ui = self.ui.read(cx);
            if ui.deep_matches.is_some() || ui.deep_searching {
                self.ui
                    .update(cx, |ui, cx| ui.set_deep_search(None, false, cx));
            }
            return;
        };
        let now = cx.background_executor().now();
        let last = self.last_run.as_ref().filter(|(last, _)| *last == key);
        // New text: wait for a pause in typing. Same text, new traffic: refresh, but not
        // on every batch, and never starve because batches keep coming.
        let delay = match last {
            None => TYPING_DELAY,
            Some((_, at)) => REFRESH_INTERVAL
                .saturating_sub(now.saturating_duration_since(*at))
                .max(MIN_REFRESH_DELAY),
        };
        if last.is_none() {
            self.ui.update(cx, |ui, cx| {
                let matches = ui.deep_matches.take();
                ui.set_deep_search(matches, true, cx)
            });
        }

        let ui = self.ui.clone();
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(search) = this.update(cx, |this, cx| {
                this.last_run = Some((key.clone(), cx.background_executor().now()));
                (this.search)(key.1, key.0, cx)
            }) else {
                return;
            };
            let result = search.await;
            // Dropped meanwhile means the answer is for a search nobody wants any more.
            let _ = this.update(cx, |_, cx| {
                ui.update(cx, |ui, cx| match result {
                    Ok(ids) => ui.set_deep_search(Some(ids.into_iter().collect()), false, cx),
                    Err(error) => {
                        ui.set_deep_search(Some(HashSet::new()), false, cx);
                        ui.show_toast(format!("Search failed: {error}"), cx);
                    }
                })
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};
    use proxyboy_core::flow::{FlowEvent, FlowSource, FlowState, FlowSummary};
    use proxyboy_logic::filters::{ProtocolFilter, Scope, TextField};

    fn flow(id: u64, host: &str, scheme: &str) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: format!("{scheme}://{host}/{id}"),
            scheme: scheme.into(),
            host: host.into(),
            path: format!("/{id}"),
            client: "curl".into(),
            client_addr: "127.0.0.1:1".into(),
            status: Some(200),
            state: FlowState::Completed,
            started_at: 0,
            duration_ms: None,
            request_size: 0,
            response_size: None,
            request_content_type: None,
            response_content_type: None,
            http_version: "HTTP/1.1".into(),
            source: FlowSource::Proxy,
            tags: vec![],
            rule_ids: vec![],
            is_websocket: false,
            error: None,
        }
    }

    fn flows() -> Flows {
        let mut flows = Flows::default();
        flows.apply(vec![FlowEvent::Upsert {
            flows: vec![
                flow(1, "a.test", "http"),
                flow(2, "b.test", "https"),
                flow(4, "a.test", "https"),
            ],
        }]);
        flows
    }

    #[gpui::test]
    fn visible_flows_keep_arrival_order_and_follow_the_filters(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let flows = flows();
        ui.update(cx, |ui, cx| {
            assert_eq!(visible_flows(&flows, ui), [1, 2, 4]);
            ui.set_protocol(ProtocolFilter::Https, cx);
            assert_eq!(visible_flows(&flows, ui), [2, 4]);
            ui.set_protocol(ProtocolFilter::All, cx);
            ui.set_scope(
                Scope {
                    host: Some("a.test".into()),
                    ..Scope::default()
                },
                cx,
            );
            assert_eq!(visible_flows(&flows, ui), [1, 4]);
        });
    }

    #[gpui::test]
    fn the_text_filter_applies_only_while_the_find_row_is_open(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let flows = flows();
        ui.update(cx, |ui, cx| {
            ui.set_text_filter(
                |text| {
                    text.field = TextField::Host;
                    text.text = "b.test".into();
                },
                cx,
            );
            assert_eq!(visible_flows(&flows, ui), [1, 2, 4]);
            ui.set_find_open(true, cx);
            assert_eq!(visible_flows(&flows, ui), [2]);
        });
    }

    #[gpui::test]
    fn pinned_only_shows_the_pinned_hosts(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let flows = flows();
        ui.update(cx, |ui, cx| {
            ui.toggle_pinned("b.test", cx);
            ui.set_scope(
                Scope {
                    pinned_only: true,
                    ..Scope::default()
                },
                cx,
            );
            assert_eq!(visible_flows(&flows, ui), [2]);
        });
    }

    #[gpui::test]
    fn the_memo_recomputes_only_when_flows_or_filters_moved(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let mut flows = flows();
        let mut memo = VisibleFlows::default();
        ui.update(cx, |ui, cx| {
            assert!(memo.refresh(&flows, ui));
            assert!(!memo.refresh(&flows, ui));
            flows.apply(vec![FlowEvent::Removed { ids: vec![2] }]);
            assert!(memo.refresh(&flows, ui));
            assert_eq!(**memo.ids(), [1, 4]);
            ui.set_protocol(ProtocolFilter::Http, cx);
            assert!(memo.refresh(&flows, ui));
            assert_eq!(**memo.ids(), [1]);
        });
    }

    type Calls = Rc<std::cell::RefCell<Vec<(String, SearchScope)>>>;

    /// A search that answers at once with `answer`, counting its calls.
    fn fake_search(answer: SearchResult) -> (Search, Calls) {
        let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = calls.clone();
        let search: Search = Rc::new(move |query, scope, _| {
            seen.borrow_mut().push((query, scope));
            Box::pin(futures::future::ready(answer.clone()))
        });
        (search, calls)
    }

    fn search_body(ui: &Entity<Ui>, text: &str, cx: &mut TestAppContext) {
        ui.update(cx, |ui, cx| {
            ui.set_find_open(true, cx);
            ui.set_text_filter(
                |filter| {
                    filter.field = TextField::ResponseBody;
                    filter.text = text.into();
                },
                cx,
            );
        });
    }

    #[gpui::test]
    fn a_deep_search_waits_for_a_pause_in_typing(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let flows = cx.new(|_| flows());
        let (search, calls) = fake_search(Ok(vec![2]));
        let _deep = cx.new(|cx| DeepSearch::with_search(ui.clone(), flows.clone(), search, cx));
        search_body(&ui, "  token ", cx);
        cx.run_until_parked();
        ui.read_with(cx, |ui, _| {
            assert!(ui.deep_searching);
            assert_eq!(ui.deep_matches, None);
        });
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        assert!(calls.borrow().is_empty());
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        assert_eq!(
            *calls.borrow(),
            [("token".to_string(), SearchScope::ResponseBody)]
        );
        ui.read_with(cx, |ui, _| {
            assert!(!ui.deep_searching);
            assert_eq!(ui.deep_matches, Some(HashSet::from([2])));
        });
        let shown = ui.read_with(cx, |ui, cx| visible_flows(flows.read(cx), ui));
        assert_eq!(shown, [2]);

        // New traffic refreshes the same search without the typing pause or the spinner.
        flows.update(cx, |flows, cx| {
            flows.apply(vec![FlowEvent::Upsert {
                flows: vec![flow(5, "c.test", "http")],
            }]);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!ui.read_with(cx, |ui, _| ui.deep_searching));
        cx.executor().advance_clock(Duration::from_millis(1000));
        cx.run_until_parked();
        assert_eq!(calls.borrow().len(), 2);
    }

    #[gpui::test]
    fn a_table_field_or_a_closed_row_drops_the_deep_matches(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let flows = cx.new(|_| flows());
        let (search, calls) = fake_search(Ok(vec![1]));
        let _deep = cx.new(|cx| DeepSearch::with_search(ui.clone(), flows, search, cx));
        search_body(&ui, "token", cx);
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.run_until_parked();
        assert!(ui.read_with(cx, |ui, _| ui.deep_matches.is_some()));
        ui.update(cx, |ui, cx| ui.close_find(cx));
        cx.run_until_parked();
        ui.read_with(cx, |ui, _| {
            assert_eq!(ui.deep_matches, None);
            assert!(!ui.deep_searching);
        });
        // Typing then closing before the pause is over sends nothing.
        ui.update(cx, |ui, cx| {
            ui.set_find_open(true, cx);
            ui.set_text_filter(|filter| filter.text = "other".into(), cx);
        });
        cx.run_until_parked();
        ui.update(cx, |ui, cx| {
            ui.set_text_filter(|filter| filter.field = TextField::Host, cx)
        });
        cx.executor().advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        assert_eq!(calls.borrow().len(), 1);
    }

    #[gpui::test]
    fn a_failed_search_finds_nothing_and_says_why(cx: &mut TestAppContext) {
        let ui = cx.new(Ui::new);
        let flows = cx.new(|_| flows());
        let (search, _) = fake_search(Err("the engine stopped".into()));
        let _deep = cx.new(|cx| DeepSearch::with_search(ui.clone(), flows, search, cx));
        search_body(&ui, "token", cx);
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.run_until_parked();
        ui.read_with(cx, |ui, _| {
            assert_eq!(ui.deep_matches, Some(HashSet::new()));
            assert_eq!(
                ui.toast.as_ref().map(|t| t.to_string()),
                Some("Search failed: the engine stopped".to_string())
            );
        });
    }
}
