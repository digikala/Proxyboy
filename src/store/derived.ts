import { useEffect, useMemo, useRef } from 'react';
import { getBackend } from '../lib/backend';
import { buildPredicate, isDeepField } from '../lib/filters';
import type { FlowSummary, TraceLine } from '../lib/types';
import { useFlows } from './flows';
import { activeTextFilter, useUi } from './ui';

/** Flows that pass the current filters, in arrival order. */
export function useVisibleFlows(): FlowSummary[] {
  const version = useFlows((s) => s.version);
  const filter = useUi((s) => s.filter);
  const findOpen = useUi((s) => s.findOpen);
  const pinnedHosts = useUi((s) => s.pinnedHosts);
  const deepMatches = useUi((s) => s.deepMatches);
  return useMemo(() => {
    const { byId, order } = useFlows.getState();
    const matches = buildPredicate({ ...filter, text: activeTextFilter({ filter, findOpen }) }, pinnedHosts, deepMatches);
    const out: FlowSummary[] = [];
    for (const id of order) {
      const flow = byId.get(id);
      if (flow && matches(flow)) out.push(flow);
    }
    return out;
    // `version` stands in for the mutable store contents.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version, filter, findOpen, pinnedHosts, deepMatches]);
}

/** A row of the trace: a trace line or a flow. */
export type TraceRow = { kind: 'line'; id: number; line: TraceLine } | { kind: 'request'; id: number; flow: FlowSummary };

/**
 * Trace lines and requests that pass the trace's filter, in the order they happened.
 * Both take their ids from one sequence, so merging by id is merging by arrival.
 */
export function useTraceRows(): TraceRow[] {
  const version = useFlows((s) => s.version);
  const traceVersion = useFlows((s) => s.traceVersion);
  const filter = useUi((s) => s.traceFilter);
  return useMemo(() => {
    const { byId, order, traceLines } = useFlows.getState();
    const needle = filter.text.trim().toLowerCase();
    const has = (text: string | null) => text !== null && text.toLowerCase().includes(needle);
    // Levels and tags pick trace lines; flows have neither and are kept or hidden as a whole.
    // A line without a tag is shown only while no tag is chosen.
    const showsLine = (line: TraceLine) =>
      (filter.levels.length === 0 || filter.levels.includes(line.level)) &&
      (filter.tags.length === 0 || (line.tag !== null && filter.tags.includes(line.tag))) &&
      (!needle || has(line.message) || has(line.tag) || has(line.client) || (line.data != null && has(JSON.stringify(line.data))));
    const showsFlow = (flow: FlowSummary) => !needle || has(flow.url) || has(flow.method) || has(flow.client) || has(String(flow.status ?? ''));

    const rows: TraceRow[] = [];
    const lines = [...traceLines.values()];
    let next = 0;
    const takeLinesBefore = (id: number) => {
      for (; next < lines.length && lines[next].id < id; next++) {
        if (showsLine(lines[next])) rows.push({ kind: 'line', id: lines[next].id, line: lines[next] });
      }
    };
    for (const id of order) {
      takeLinesBefore(id);
      const flow = byId.get(id);
      if (flow && filter.showRequests && showsFlow(flow)) rows.push({ kind: 'request', id, flow });
    }
    takeLinesBefore(Infinity);
    return rows;
    // The version counters stand in for the mutable store contents.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version, traceVersion, filter]);
}

/** How long typing must pause before a full-text search is sent. */
const TYPING_DELAY_MS = 250;
/** While traffic keeps arriving, results are refreshed at most this often. */
const REFRESH_INTERVAL_MS = 1000;

/**
 * Keeps `deepMatches` in the UI store in step with the text filter when it targets
 * headers or bodies. Call once, near the root.
 */
export function useDeepSearch(): void {
  const filter = useUi((s) => s.filter);
  const findOpen = useUi((s) => s.findOpen);
  const text = activeTextFilter({ filter, findOpen });
  const version = useFlows((s) => s.version);
  const query = text.text.trim();
  const scope = text.enabled && query && isDeepField(text.field) ? text.field : null;
  const lastRun = useRef({ key: '', at: 0 });

  useEffect(() => {
    const { setDeepSearch } = useUi.getState();
    if (!scope) {
      if (useUi.getState().deepMatches !== null || useUi.getState().deepSearching) setDeepSearch(null, false);
      return;
    }
    const key = `${scope}\n${query}`;
    const typed = key !== lastRun.current.key;
    // New text: wait for a pause in typing. Same text, new traffic: refresh, but not
    // on every batch, and never starve because batches keep coming.
    const delay = typed ? TYPING_DELAY_MS : Math.max(100, REFRESH_INTERVAL_MS - (Date.now() - lastRun.current.at));
    if (typed) setDeepSearch(useUi.getState().deepMatches, true);

    let cancelled = false;
    const timer = setTimeout(async () => {
      lastRun.current = { key, at: Date.now() };
      try {
        const ids = await (await getBackend()).searchFlows(query, scope);
        if (!cancelled) setDeepSearch(new Set(ids), false);
      } catch (error) {
        if (!cancelled) {
          setDeepSearch(new Set(), false);
          useUi.getState().showToast(`Search failed: ${String(error)}`);
        }
      }
    }, delay);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [scope, query, version]);
}

export interface HostNode {
  host: string;
  count: number;
}

export interface ClientNode {
  client: string;
  count: number;
  hosts: HostNode[];
}

export interface SourcesTree {
  clients: ClientNode[];
  hosts: HostNode[];
  total: number;
}

/** Client → host and host trees for the sources column, built from every captured flow. */
export function useSourcesTree(): SourcesTree {
  const version = useFlows((s) => s.version);
  return useMemo(() => {
    const { byId } = useFlows.getState();
    const clients = new Map<string, Map<string, number>>();
    const hosts = new Map<string, number>();
    for (const flow of byId.values()) {
      hosts.set(flow.host, (hosts.get(flow.host) ?? 0) + 1);
      let perClient = clients.get(flow.client);
      if (!perClient) clients.set(flow.client, (perClient = new Map()));
      perClient.set(flow.host, (perClient.get(flow.host) ?? 0) + 1);
    }
    const toNodes = (map: Map<string, number>): HostNode[] =>
      [...map.entries()].map(([host, count]) => ({ host, count })).sort((a, b) => a.host.localeCompare(b.host));
    return {
      clients: [...clients.entries()]
        .map(([client, map]) => ({ client, hosts: toNodes(map), count: [...map.values()].reduce((a, b) => a + b, 0) }))
        .sort((a, b) => a.client.localeCompare(b.client)),
      hosts: toNodes(hosts),
      total: byId.size,
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version]);
}
