//! What is derived from the stores, from `src/store/derived.ts`: the flows that pass the
//! current filters (`useVisibleFlows`). Not an entity (ARCHITECTURE.md §4): the flow
//! table owns the memo and recomputes it only when the flows or the filters moved.
//!
//! The deep search (`useDeepSearch`) is the find row's (WP11); it writes
//! `Ui.deep_matches`, which moves `Ui.filter_version` and so reaches this memo.

use std::collections::HashSet;
use std::rc::Rc;

use crate::logic::filters::{build_predicate, FilterState};
use crate::model::flows::Flows;
use crate::model::ui::{active_text_filter, Ui};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::filters::{ProtocolFilter, Scope, TextField};
    use gpui::{AppContext as _, TestAppContext};
    use proxy_core::flow::{FlowEvent, FlowSource, FlowState, FlowSummary};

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
}
