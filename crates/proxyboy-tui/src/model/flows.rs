//! `Flows`: ported from `crates/proxyboy-app/src/model/flows.rs` (flows.ts). Filled only
//! by the flow batches of the loop (`Msg::Flows`); `apply` is flows.ts `apply` line for
//! line.

use std::collections::{HashMap, HashSet};

use proxyboy_core::flow::{FlowEvent, FlowSummary};
use proxyboy_core::TraceLine;

#[derive(Default)]
pub struct Flows {
    /// `version` changes whenever the contents do.
    pub by_id: HashMap<u64, FlowSummary>,
    /// Ids in arrival order.
    pub order: Vec<u64>,
    pub version: u64,
    /// Trace lines sent by apps, by id. `trace_version` changes whenever the contents do.
    pub trace_lines: HashMap<u64, TraceLine>,
    pub trace_version: u64,
}

impl Flows {
    /// True when flows or trace lines changed: the screen is drawn again.
    #[must_use]
    pub fn apply(&mut self, events: Vec<FlowEvent>) -> bool {
        let mut flows_changed = false;
        let mut lines_changed = false;
        for event in events {
            match event {
                FlowEvent::Cleared => {
                    self.by_id.clear();
                    self.order.clear();
                    self.trace_lines.clear();
                    flows_changed = true;
                    lines_changed = true;
                }
                FlowEvent::Removed { ids } => {
                    let gone: HashSet<u64> = ids.into_iter().collect();
                    for id in &gone {
                        self.by_id.remove(id);
                        self.trace_lines.remove(id);
                    }
                    self.order.retain(|id| !gone.contains(id));
                    flows_changed = true;
                    lines_changed = true;
                }
                FlowEvent::TraceLines { lines } => {
                    for line in lines {
                        self.trace_lines.insert(line.id, line);
                    }
                    lines_changed = true;
                }
                FlowEvent::Upsert { flows } => {
                    flows_changed = true;
                    for flow in flows {
                        if !self.by_id.contains_key(&flow.id) {
                            self.order.push(flow.id);
                        }
                        self.by_id.insert(flow.id, flow);
                    }
                }
            }
        }
        // Separate counters, so a burst of trace lines does not recompute what is derived
        // from flows.
        self.version += u64::from(flows_changed);
        self.trace_version += u64::from(lines_changed);
        flows_changed || lines_changed
    }
}

#[cfg(test)]
pub(crate) mod test_data {
    use proxyboy_core::flow::{FlowSource, FlowState, FlowSummary};
    use proxyboy_core::{TraceLevel, TraceLine};

    pub fn flow(id: u64, host: &str, scheme: &str, status: Option<u16>) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: format!("{scheme}://{host}/{id}"),
            scheme: scheme.into(),
            host: host.into(),
            path: format!("/{id}"),
            client: "test".into(),
            client_addr: "127.0.0.1:1".into(),
            status,
            state: if status.is_some() {
                FlowState::Completed
            } else {
                FlowState::Pending
            },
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

    pub fn line(id: u64) -> TraceLine {
        TraceLine {
            id,
            time: 0,
            level: TraceLevel::Info,
            tag: None,
            message: format!("line {id}"),
            data: None,
            client: "test".into(),
            client_addr: "127.0.0.1:1".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_data::line;
    use super::*;

    fn flow(id: u64, status: Option<u16>) -> FlowSummary {
        super::test_data::flow(id, "a.test", "http", status)
    }

    #[test]
    fn upserts_keep_arrival_order_and_the_newest_state() {
        let mut flows = Flows::default();
        assert!(flows.apply(vec![FlowEvent::Upsert {
            flows: vec![flow(1, None), flow(2, None)],
        }]));
        assert!(flows.apply(vec![FlowEvent::Upsert {
            flows: vec![flow(1, Some(200))],
        }]));
        assert_eq!(flows.order, [1, 2]);
        assert_eq!(flows.by_id[&1].status, Some(200));
        assert_eq!((flows.version, flows.trace_version), (2, 0));
        // An empty batch changes nothing and asks for no redraw.
        assert!(!flows.apply(vec![]));
    }

    #[test]
    fn trace_lines_move_only_their_own_counter() {
        let mut flows = Flows::default();
        assert!(flows.apply(vec![FlowEvent::TraceLines {
            lines: vec![line(3)],
        }]));
        assert_eq!((flows.version, flows.trace_version), (0, 1));
        assert!(flows.trace_lines.contains_key(&3));
    }

    #[test]
    fn removal_and_clear_drop_flows_and_lines() {
        let mut flows = Flows::default();
        let _ = flows.apply(vec![
            FlowEvent::Upsert {
                flows: vec![flow(1, None), flow(2, None)],
            },
            FlowEvent::TraceLines {
                lines: vec![line(3)],
            },
            FlowEvent::Removed { ids: vec![1, 3] },
        ]);
        assert_eq!(flows.order, [2]);
        assert!(flows.trace_lines.is_empty() && !flows.by_id.contains_key(&1));
        assert_eq!((flows.version, flows.trace_version), (1, 1));

        // The replay a new subscription or a lag starts with.
        let _ = flows.apply(vec![
            FlowEvent::Cleared,
            FlowEvent::Upsert {
                flows: vec![flow(5, None)],
            },
        ]);
        assert_eq!(flows.order, [5]);
        assert_eq!(flows.by_id.len(), 1);
    }
}
