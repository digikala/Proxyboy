import { create } from 'zustand';
import { getBackend } from '../lib/backend';
import type { FlowEvent, FlowSummary, TraceLine } from '../lib/types';

interface FlowsState {
  /** Mutated in place for speed; `version` changes whenever the contents do. */
  byId: Map<number, FlowSummary>;
  /** Ids in arrival order. */
  order: number[];
  version: number;
  /** Trace lines sent by apps, by id. Mutated in place; `traceVersion` changes whenever the contents do. */
  traceLines: Map<number, TraceLine>;
  traceVersion: number;
  apply(events: FlowEvent[]): void;
}

export const useFlows = create<FlowsState>((set, get) => ({
  byId: new Map(),
  order: [],
  version: 0,
  traceLines: new Map(),
  traceVersion: 0,
  apply(events) {
    const { byId, traceLines } = get();
    let { order } = get();
    let flowsChanged = false;
    let linesChanged = false;
    for (const event of events) {
      if (event.type === 'cleared') {
        byId.clear();
        order = [];
        traceLines.clear();
        flowsChanged = linesChanged = true;
      } else if (event.type === 'removed') {
        const gone = new Set(event.ids);
        gone.forEach((id) => {
          byId.delete(id);
          traceLines.delete(id);
        });
        order = order.filter((id) => !gone.has(id));
        flowsChanged = linesChanged = true;
      } else if (event.type === 'traceLines') {
        for (const line of event.lines) traceLines.set(line.id, line);
        linesChanged = true;
      } else {
        flowsChanged = true;
        let appended = false;
        for (const flow of event.flows) {
          if (!byId.has(flow.id)) {
            if (!appended) {
              order = order.slice();
              appended = true;
            }
            order.push(flow.id);
          }
          byId.set(flow.id, flow);
        }
      }
    }
    // Separate counters, so a burst of trace lines does not recompute what is derived from flows.
    set({ order, version: get().version + (flowsChanged ? 1 : 0), traceVersion: get().traceVersion + (linesChanged ? 1 : 0) });
  },
}));

let started = false;

/** Subscribes to the backend once and applies events in batches (about 20 per second). */
export async function startFlowStream(): Promise<void> {
  if (started) return;
  started = true;
  const backend = await getBackend();
  let queue: FlowEvent[] = [];
  let scheduled = false;
  await backend.subscribeFlows((event) => {
    queue.push(event);
    if (scheduled) return;
    scheduled = true;
    // A timer rather than requestAnimationFrame: frames stop while the window is hidden,
    // and the queue would then grow without bound.
    setTimeout(() => {
      scheduled = false;
      const batch = queue;
      queue = [];
      useFlows.getState().apply(batch);
    }, 50);
  });
}
