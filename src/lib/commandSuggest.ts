// What the command bar offers while a URL is being typed, worked out from the captured
// flows. Pure, tested in commandSuggest.test.ts.
//
// CONTRACT: the exported names and types of this file are relied on by the command bar
// (components/CommandBar.tsx). Fill in the bodies; do not change a signature.

import { matchesUrl } from './filters';
import type { FlowSummary } from './types';

export interface UrlSuggestion {
  /** The method of the flows it stands for, or `ANY` for the "everything below" row. */
  method: string;
  /** Host and path without scheme or query, as listed: `api.shop.test/v1/promotions/banner`. Ends in `*` on the "everything below" row. */
  label: string;
  /** Where the typed text sits in `label`, to draw it bold: start and end offsets, or null when it is not there as such. */
  typed: [number, number] | null;
  /** The pattern that goes into the field when the row is accepted. */
  pattern: string;
  /** How many captured flows it stands for. */
  count: number;
  /** True on the one row that takes everything that starts with the typed text. */
  below: boolean;
}

/**
 * Endpoints among the captured flows that contain the typed text: distinct method + host
 * + path (query left out), most frequent first, at most `limit` of them, followed by one
 * "everything below" row when the typed text is not empty.
 */
export function suggestUrls(flows: Iterable<FlowSummary>, typed: string, limit = 6): UrlSuggestion[] {
  const all = [...flows];
  // The scheme and a trailing star say how the rule will be written, not what to look for in the list.
  const bare = typed.replace(/^[a-z*][a-z0-9+.*-]*:\/\//i, '').replace(/\*+$/, '');
  const needle = bare.toLowerCase();

  const groups = new Map<string, { method: string; label: string; count: number; newest: FlowSummary }>();
  for (const flow of all) {
    const pathname = flow.path.split('?')[0];
    const label = flow.host + pathname;
    const key = `${flow.method} ${label}`;
    const group = groups.get(key);
    if (!group) groups.set(key, { method: flow.method, label, count: 1, newest: flow });
    else {
      group.count += 1;
      if (flow.id > group.newest.id) group.newest = flow;
    }
  }

  const rows: UrlSuggestion[] = [...groups.values()]
    .filter((g) => g.label.toLowerCase().includes(needle))
    .sort((a, b) => b.count - a.count || (a.label < b.label ? -1 : a.label > b.label ? 1 : 0) || (a.method < b.method ? -1 : a.method > b.method ? 1 : 0))
    .slice(0, limit)
    .map((g) => {
      const start = g.label.toLowerCase().indexOf(needle);
      return {
        method: g.method,
        label: g.label,
        typed: needle ? ([start, start + needle.length] as [number, number]) : null,
        pattern: `${g.newest.scheme}://${g.label}*`,
        count: g.count,
        below: false,
      };
    });

  if (needle) {
    const pattern = `${typed.replace(/\*+$/, '')}*`;
    const count = countMatching(all, pattern);
    if (count > 0) rows.push({ method: 'ANY', label: `${bare}*`, typed: [0, bare.length], pattern, count, below: true });
  }
  return rows;
}

/**
 * How many captured flows a rule with this pattern would match, in wildcard mode, as the
 * engine would (`matchesUrl` in filters.ts). `method` null or `ANY` matches every method.
 */
export function countMatching(flows: Iterable<FlowSummary>, pattern: string, method?: string | null): number {
  if (!pattern) return 0;
  const wanted = (method ?? '').toUpperCase();
  const anyMethod = wanted === '' || wanted === 'ANY';
  let count = 0;
  for (const flow of flows) {
    if (!anyMethod && flow.method.toUpperCase() !== wanted) continue;
    if (matchesUrl(pattern, 'wildcard', false, flow.url)) count += 1;
  }
  return count;
}
