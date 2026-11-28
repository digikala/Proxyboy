/** Order of the pinned hosts in the sources column: by name, busiest first, last pinned first, or as arranged by dragging. */
export type PinnedSort = 'name' | 'requests' | 'recent' | 'manual';

export const PINNED_SORTS: readonly PinnedSort[] = ['name', 'requests', 'recent', 'manual'];

/**
 * Every pinned host in the chosen order, including hosts with no traffic at the moment.
 * `pinnedHosts` iterates in the order the hosts were pinned; `manual` is the order left
 * by the last drag, and a host pinned since then goes after it.
 */
export function orderPinned(pinnedHosts: ReadonlySet<string>, counts: ReadonlyMap<string, number>, sort: PinnedSort, manual: readonly string[]): string[] {
  const hosts = [...pinnedHosts];
  switch (sort) {
    case 'name':
      return hosts.sort((a, b) => a.localeCompare(b));
    case 'requests':
      return hosts.sort((a, b) => (counts.get(b) ?? 0) - (counts.get(a) ?? 0) || a.localeCompare(b));
    case 'recent':
      return hosts.reverse();
    case 'manual': {
      const position = new Map(manual.map((host, index) => [host, index]));
      // The sort is stable, so hosts without a position keep their pin order.
      return hosts.sort((a, b) => (position.get(a) ?? manual.length) - (position.get(b) ?? manual.length));
    }
  }
}

/**
 * Moves `host` so that it sits before the item now at `index` of `shown` (at the end
 * when `index` is `shown.length`). `shown` is the part of `all` that is on screen, in
 * the same order; the other items of `all` keep their places. Returns null when the
 * move changes nothing.
 */
export function movePinned(all: readonly string[], shown: readonly string[], host: string, index: number): string[] | null {
  const from = shown.indexOf(host);
  if (from < 0 || index === from || index === from + 1) return null;
  const moved = shown.filter((other) => other !== host);
  moved.splice(index > from ? index - 1 : index, 0, host);
  const onScreen = new Set(shown);
  let next = 0;
  return all.map((other) => (onScreen.has(other) ? moved[next++] : other));
}
