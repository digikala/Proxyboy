//! In-memory flow store: a capped ring of flows plus a broadcast of changes.
//!
//! Trace lines sent by apps live here too. They take their ids from the same sequence as
//! flows, so sorting both by id gives the order in which things happened.

use crate::flow::{Flow, FlowDetail, FlowEvent, FlowSummary, SearchScope};
use crate::trace::{NewTraceLine, TraceLine};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

/// How many trace lines are kept; older ones make room for newer ones.
pub const MAX_TRACE_LINES: usize = 10_000;

struct Inner {
    flows: HashMap<u64, Flow>,
    order: VecDeque<u64>,
    /// Sorted by id.
    trace_lines: VecDeque<TraceLine>,
}

pub struct FlowStore {
    inner: Mutex<Inner>,
    next_id: AtomicU64,
    max_flows: AtomicUsize,
    capturing: AtomicBool,
    events: broadcast::Sender<FlowEvent>,
}

impl FlowStore {
    pub fn new(max_flows: usize) -> Self {
        // Slow subscribers lag and resync from a snapshot; see `subscribe`.
        let (events, _) = broadcast::channel(4096);
        Self {
            inner: Mutex::new(Inner {
                flows: HashMap::new(),
                order: VecDeque::new(),
                trace_lines: VecDeque::new(),
            }),
            next_id: AtomicU64::new(1),
            max_flows: AtomicUsize::new(max_flows.max(1)),
            capturing: AtomicBool::new(true),
            events,
        }
    }

    pub fn capturing(&self) -> bool {
        self.capturing.load(Ordering::Relaxed)
    }

    pub fn set_capturing(&self, capturing: bool) {
        self.capturing.store(capturing, Ordering::Relaxed);
    }

    pub fn set_max_flows(&self, max_flows: usize) {
        self.max_flows.store(max_flows.max(1), Ordering::Relaxed);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<FlowEvent> {
        self.events.subscribe()
    }

    pub fn snapshot(&self) -> Vec<FlowSummary> {
        let inner = self.inner.lock().unwrap();
        inner
            .order
            .iter()
            .filter_map(|id| inner.flows.get(id))
            .map(|f| f.summary.clone())
            .collect()
    }

    pub fn detail(&self, id: u64) -> Option<FlowDetail> {
        // Clone under the lock, decode bodies outside it: decompression can take a while.
        let flow = self.inner.lock().unwrap().flows.get(&id).cloned();
        flow.map(|f| f.detail())
    }

    /// Ids of the flows that contain `query` in the given part, oldest first.
    /// The match is a case-insensitive substring; bodies are searched decompressed.
    /// This decodes bodies, so call it off the async runtime's worker threads.
    pub fn search(&self, query: &str, scope: SearchScope) -> Vec<u64> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        // Work on a copy so the proxy keeps recording while a large search runs.
        // Bodies are reference-counted, so the copy is headers and metadata only.
        let flows: Vec<Flow> = {
            let inner = self.inner.lock().unwrap();
            inner
                .order
                .iter()
                .filter_map(|id| inner.flows.get(id))
                .cloned()
                .collect()
        };
        flows
            .iter()
            .filter(|flow| flow.contains(&needle, scope))
            .map(|flow| flow.summary.id)
            .collect()
    }

    /// The id of the newest flow or trace line ever stored, or 0 before the first. Ids only
    /// grow, so "everything after this" means everything captured from now on.
    pub fn last_id(&self) -> u64 {
        self.next_id.load(Ordering::Relaxed) - 1
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The trace lines kept, oldest first.
    pub fn trace_lines(&self) -> Vec<TraceLine> {
        self.inner
            .lock()
            .unwrap()
            .trace_lines
            .iter()
            .cloned()
            .collect()
    }

    pub fn trace_line_count(&self) -> usize {
        self.inner.lock().unwrap().trace_lines.len()
    }

    /// Stores a trace line and returns its id.
    pub fn insert_trace_line(
        &self,
        line: NewTraceLine,
        client: String,
        client_addr: String,
    ) -> u64 {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut evicted = Vec::new();
        let entry = {
            let mut inner = self.inner.lock().unwrap();
            // The id is taken under the lock so that the ring stays sorted by id.
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let entry = TraceLine {
                id,
                time,
                level: line.level,
                tag: line.tag,
                message: line.message,
                data: line.data,
                client,
                client_addr,
            };
            inner.trace_lines.push_back(entry.clone());
            while inner.trace_lines.len() > MAX_TRACE_LINES {
                if let Some(old) = inner.trace_lines.pop_front() {
                    evicted.push(old.id);
                }
            }
            entry
        };
        let id = entry.id;
        if !evicted.is_empty() {
            let _ = self.events.send(FlowEvent::Removed { ids: evicted });
        }
        let _ = self
            .events
            .send(FlowEvent::TraceLines { lines: vec![entry] });
        id
    }

    /// Names the sender of a flow or trace line, once it has been looked up. No-op when the
    /// entry is gone.
    pub fn set_client(&self, id: u64, name: String) {
        let event = {
            let mut inner = self.inner.lock().unwrap();
            if let Some(flow) = inner.flows.get_mut(&id) {
                flow.summary.client = name;
                FlowEvent::Upsert {
                    flows: vec![flow.summary.clone()],
                }
            } else if let Ok(index) = inner.trace_lines.binary_search_by_key(&id, |line| line.id) {
                inner.trace_lines[index].client = name;
                FlowEvent::TraceLines {
                    lines: vec![inner.trace_lines[index].clone()],
                }
            } else {
                return;
            }
        };
        let _ = self.events.send(event);
    }

    /// Stores a new flow and returns its id. The id in `flow.summary` is overwritten.
    pub fn insert(&self, mut flow: Flow) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        flow.summary.id = id;
        let summary = flow.summary.clone();
        let mut evicted = Vec::new();
        {
            let mut inner = self.inner.lock().unwrap();
            inner.flows.insert(id, flow);
            inner.order.push_back(id);
            let max = self.max_flows.load(Ordering::Relaxed);
            while inner.order.len() > max {
                if let Some(old) = inner.order.pop_front() {
                    inner.flows.remove(&old);
                    evicted.push(old);
                }
            }
        }
        if !evicted.is_empty() {
            let _ = self.events.send(FlowEvent::Removed { ids: evicted });
        }
        let _ = self.events.send(FlowEvent::Upsert {
            flows: vec![summary],
        });
        id
    }

    /// Applies `change` to a flow and announces the new summary. No-op when the flow is gone.
    pub fn update(&self, id: u64, change: impl FnOnce(&mut Flow)) {
        let summary = {
            let mut inner = self.inner.lock().unwrap();
            let Some(flow) = inner.flows.get_mut(&id) else {
                return;
            };
            change(flow);
            flow.summary.clone()
        };
        let _ = self.events.send(FlowEvent::Upsert {
            flows: vec![summary],
        });
    }

    /// Removes the given flows and trace lines, or everything when `ids` is `None`.
    pub fn clear(&self, ids: Option<Vec<u64>>) {
        match ids {
            None => {
                {
                    let mut inner = self.inner.lock().unwrap();
                    inner.flows.clear();
                    inner.order.clear();
                    inner.trace_lines.clear();
                }
                let _ = self.events.send(FlowEvent::Cleared);
            }
            Some(ids) => {
                {
                    let mut inner = self.inner.lock().unwrap();
                    for id in &ids {
                        inner.flows.remove(id);
                    }
                    let inner = &mut *inner;
                    inner.order.retain(|id| inner.flows.contains_key(id));
                    let gone: HashSet<u64> = ids.iter().copied().collect();
                    inner.trace_lines.retain(|line| !gone.contains(&line.id));
                }
                let _ = self.events.send(FlowEvent::Removed { ids });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{FlowSource, FlowState};

    fn flow(path: &str) -> Flow {
        Flow {
            summary: FlowSummary {
                id: 0,
                method: "GET".into(),
                url: format!("http://example.test{path}"),
                scheme: "http".into(),
                host: "example.test".into(),
                path: path.into(),
                client: "This Mac".into(),
                client_addr: "127.0.0.1:5000".into(),
                status: Some(200),
                state: FlowState::Completed,
                started_at: 0,
                duration_ms: Some(1),
                request_size: 0,
                response_size: Some(0),
                request_content_type: None,
                response_content_type: None,
                http_version: "HTTP/1.1".into(),
                source: FlowSource::Proxy,
                tags: Vec::new(),
                rule_ids: Vec::new(),
                is_websocket: false,
                error: None,
            },
            request_headers: Vec::new(),
            response_headers: Vec::new(),
            request_body: None,
            response_body: None,
            status_text: None,
            upstream_url: None,
            requested_url: None,
        }
    }

    fn trace(store: &FlowStore, message: &str) -> u64 {
        store.insert_trace_line(
            NewTraceLine {
                message: message.into(),
                ..NewTraceLine::default()
            },
            "This Mac".into(),
            "127.0.0.1:5000".into(),
        )
    }

    #[test]
    fn trace_lines_and_flows_share_one_id_sequence() {
        let store = FlowStore::new(100);
        let ids = [
            trace(&store, "before"),
            store.insert(flow("/a")),
            trace(&store, "after"),
            store.insert(flow("/b")),
        ];
        assert_eq!(ids, [1, 2, 3, 4]);
        assert_eq!(store.last_id(), 4);
        assert_eq!(store.len(), 2, "len counts flows only");
        assert_eq!(store.trace_line_count(), 2);
        let lines = store.trace_lines();
        assert_eq!(
            lines
                .iter()
                .map(|l| (l.id, l.message.as_str()))
                .collect::<Vec<_>>(),
            [(1, "before"), (3, "after")]
        );
        assert!(lines[0].time > 0);
    }

    #[test]
    fn clearing_covers_trace_lines() {
        let store = FlowStore::new(100);
        let first = trace(&store, "one");
        let request = store.insert(flow("/a"));
        let second = trace(&store, "two");

        store.clear(Some(vec![first, request]));
        assert!(store.is_empty());
        assert_eq!(
            store.trace_lines().iter().map(|l| l.id).collect::<Vec<_>>(),
            [second]
        );

        store.clear(None);
        assert_eq!(store.trace_line_count(), 0);
        assert_eq!(trace(&store, "later"), 4, "ids keep growing after a clear");
    }

    #[test]
    fn only_the_newest_trace_lines_are_kept() {
        let store = FlowStore::new(100);
        for i in 0..MAX_TRACE_LINES {
            trace(&store, &format!("line {i}"));
        }
        // Listen only from here on: the channel does not hold ten thousand events.
        let mut events = store.subscribe();
        for i in MAX_TRACE_LINES..MAX_TRACE_LINES + 2 {
            trace(&store, &format!("line {i}"));
        }
        let lines = store.trace_lines();
        assert_eq!(lines.len(), MAX_TRACE_LINES);
        assert_eq!(lines[0].message, "line 2");

        let mut removed = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let FlowEvent::Removed { ids } = event {
                removed.extend(ids);
            }
        }
        assert_eq!(removed, [1, 2], "dropped lines are announced");
    }

    #[test]
    fn a_sender_can_be_named_later() {
        let store = FlowStore::new(100);
        let line = trace(&store, "hello");
        let request = store.insert(flow("/a"));
        let mut events = store.subscribe();

        store.set_client(line, "node".into());
        store.set_client(request, "curl".into());
        store.set_client(99, "nobody".into());

        assert_eq!(store.trace_lines()[0].client, "node");
        assert_eq!(store.snapshot()[0].client, "curl");
        assert!(
            matches!(events.try_recv(), Ok(FlowEvent::TraceLines { lines }) if lines[0].client == "node")
        );
        assert!(
            matches!(events.try_recv(), Ok(FlowEvent::Upsert { flows }) if flows[0].client == "curl")
        );
        assert!(
            events.try_recv().is_err(),
            "an unknown id announces nothing"
        );
    }
}
