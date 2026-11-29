//! Batches flow events for the UI: many small updates become a few messages.

use proxyboy_core::flow::{FlowEvent, FlowSummary};
use proxyboy_core::store::FlowStore;
use proxyboy_core::TraceLine;
use std::collections::HashMap;
use std::time::Duration;

/// How long flow events are collected before being sent to the UI as one message.
pub const BATCH_WINDOW: Duration = Duration::from_millis(50);

/// Everything captured so far, as the events that rebuild it in an empty list.
pub fn replay(store: &FlowStore) -> Vec<FlowEvent> {
    vec![
        FlowEvent::Cleared,
        FlowEvent::Upsert {
            flows: store.snapshot(),
        },
        FlowEvent::TraceLines {
            lines: store.trace_lines(),
        },
    ]
}

/// Collects events and merges runs of upserts, keeping only the newest state per flow.
/// Runs of trace lines are joined into one event. The order of both relative to removals
/// and clears is preserved.
#[derive(Default)]
pub struct Batcher {
    out: Vec<FlowEvent>,
    upserts: Vec<FlowSummary>,
    positions: HashMap<u64, usize>,
    trace_lines: Vec<TraceLine>,
}

impl Batcher {
    pub fn push(&mut self, event: FlowEvent) {
        match event {
            FlowEvent::Upsert { flows } => {
                for flow in flows {
                    match self.positions.get(&flow.id) {
                        Some(&index) => self.upserts[index] = flow,
                        None => {
                            self.positions.insert(flow.id, self.upserts.len());
                            self.upserts.push(flow);
                        }
                    }
                }
            }
            // A line that changed (its sender got a name) simply comes again; the UI keeps the newest.
            FlowEvent::TraceLines { lines } => self.trace_lines.extend(lines),
            other => {
                self.flush_upserts();
                self.out.push(other);
            }
        }
    }

    /// Returns everything collected so far and resets the batcher.
    pub fn take(&mut self) -> Vec<FlowEvent> {
        self.flush_upserts();
        std::mem::take(&mut self.out)
    }

    fn flush_upserts(&mut self) {
        if !self.upserts.is_empty() {
            self.out.push(FlowEvent::Upsert {
                flows: std::mem::take(&mut self.upserts),
            });
            self.positions.clear();
        }
        if !self.trace_lines.is_empty() {
            self.out.push(FlowEvent::TraceLines {
                lines: std::mem::take(&mut self.trace_lines),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proxyboy_core::flow::{FlowSource, FlowState};

    fn flow(id: u64, status: Option<u16>) -> FlowSummary {
        FlowSummary {
            id,
            method: "GET".into(),
            url: format!("http://a.test/{id}"),
            scheme: "http".into(),
            host: "a.test".into(),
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

    fn upsert(id: u64, status: Option<u16>) -> FlowEvent {
        FlowEvent::Upsert {
            flows: vec![flow(id, status)],
        }
    }

    #[test]
    fn repeated_updates_collapse_to_the_latest_state() {
        let mut batcher = Batcher::default();
        batcher.push(upsert(1, None));
        batcher.push(upsert(2, None));
        batcher.push(upsert(1, Some(200)));
        let events = batcher.take();
        assert_eq!(events.len(), 1);
        let FlowEvent::Upsert { flows } = &events[0] else {
            panic!("expected an upsert")
        };
        assert_eq!(
            flows.iter().map(|f| (f.id, f.status)).collect::<Vec<_>>(),
            vec![(1, Some(200)), (2, None)]
        );
        assert!(batcher.take().is_empty(), "taking resets the batcher");
    }

    #[test]
    fn a_clear_separates_what_came_before_from_what_came_after() {
        let mut batcher = Batcher::default();
        batcher.push(upsert(1, None));
        batcher.push(FlowEvent::Cleared);
        batcher.push(upsert(1, Some(200)));
        let kinds: Vec<&str> = batcher
            .take()
            .iter()
            .map(|e| match e {
                FlowEvent::Upsert { .. } => "upsert",
                FlowEvent::TraceLines { .. } => "traceLines",
                FlowEvent::Removed { .. } => "removed",
                FlowEvent::Cleared => "cleared",
            })
            .collect();
        assert_eq!(kinds, ["upsert", "cleared", "upsert"]);
    }

    fn line(id: u64) -> FlowEvent {
        let entry = TraceLine {
            id,
            time: 0,
            level: proxyboy_core::TraceLevel::Info,
            tag: None,
            message: format!("line {id}"),
            data: None,
            client: "test".into(),
            client_addr: "127.0.0.1:1".into(),
        };
        FlowEvent::TraceLines { lines: vec![entry] }
    }

    #[test]
    fn trace_lines_are_joined_and_stay_on_their_side_of_a_removal() {
        let mut batcher = Batcher::default();
        batcher.push(line(1));
        batcher.push(upsert(2, None));
        batcher.push(line(3));
        batcher.push(FlowEvent::Removed { ids: vec![1] });
        batcher.push(line(4));
        let events = batcher.take();
        let ids: Vec<Vec<u64>> = events
            .iter()
            .map(|e| match e {
                FlowEvent::Upsert { flows } => flows.iter().map(|f| f.id).collect(),
                FlowEvent::TraceLines { lines } => lines.iter().map(|l| l.id).collect(),
                FlowEvent::Removed { ids } => ids.clone(),
                FlowEvent::Cleared => vec![],
            })
            .collect();
        assert_eq!(ids, [vec![2], vec![1, 3], vec![1], vec![4]]);
        assert!(
            matches!(events[1], FlowEvent::TraceLines { .. })
                && matches!(events[2], FlowEvent::Removed { .. })
        );
    }
}
