import { useEffect, useMemo, useRef, useState } from 'react';
import { matchesUrl } from '../../lib/filters';
import type { FlowSummary, Matcher } from '../../lib/types';
import { useFlows } from '../../store/flows';

/** How many of a rule's newest flows are kept for its screen. */
const LAST_FLOWS = 6;

export interface RuleStat {
  /** How many captured flows the rule touched. It falls as old flows are dropped from memory. */
  count: number;
  /** The newest of them, newest first. */
  last: FlowSummary[];
}

const NONE: RuleStat = { count: 0, last: [] };

/** A value that changes many times a second, passed on at most once per `ms`. */
function useSteady<T>(value: T, ms: number): T {
  const [steady, setSteady] = useState(value);
  const last = useRef(0);
  useEffect(() => {
    const timer = setTimeout(
      () => {
        last.current = Date.now();
        setSteady(value);
      },
      Math.max(0, ms - (Date.now() - last.current)),
    );
    return () => clearTimeout(timer);
  }, [value, ms]);
  return steady;
}

/** The captured flows, refreshed about once a second: a count on a rule's screen need not follow every batch. */
function useSteadyFlows(): FlowSummary[] {
  const version = useSteady(
    useFlows((s) => s.version),
    1000,
  );
  return useMemo(() => {
    const { byId, order } = useFlows.getState();
    return order.map((id) => byId.get(id)).filter((flow): flow is FlowSummary => flow !== undefined);
    // `version` stands in for the mutable store contents.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version]);
}

/**
 * For every rule that touched a captured flow: how many it touched and the newest of
 * them. Exact, because flows record the rules that acted on them (`ruleIds`).
 */
export function useRuleStats(): (ruleId: string) => RuleStat {
  const flows = useSteadyFlows();
  return useMemo(() => {
    const stats = new Map<string, RuleStat>();
    // Newest first, so the first few met for a rule are its last ones.
    for (let i = flows.length - 1; i >= 0; i -= 1) {
      const flow = flows[i];
      for (const id of flow.ruleIds) {
        let stat = stats.get(id);
        if (!stat) stats.set(id, (stat = { count: 0, last: [] }));
        stat.count += 1;
        if (stat.last.length < LAST_FLOWS) stat.last.push(flow);
      }
    }
    return (ruleId: string) => stats.get(ruleId) ?? NONE;
  }, [flows]);
}

/** How many of the captured flows a matcher takes, as the engine would decide it, and out of how many. */
export function useMatchCount(matcher: Matcher): { count: number; total: number; flows: FlowSummary[] } {
  const flows = useSteadyFlows();
  const { url, method, mode, includeSubpaths } = matcher;
  return useMemo(() => {
    const pattern = url.trim();
    const wanted = method.trim().toUpperCase();
    const any = wanted === '' || wanted === 'ANY';
    const matching = pattern ? flows.filter((flow) => (any || flow.method.toUpperCase() === wanted) && matchesUrl(pattern, mode, includeSubpaths, flow.url)) : [];
    return { count: matching.length, total: flows.length, flows: matching };
  }, [flows, url, method, mode, includeSubpaths]);
}
