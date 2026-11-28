// The pure parts of the Diff screen: reading each side, naming it, folding unchanged
// runs, and saying what one difference changed.

import type { FlowSummary } from '../../lib/types';
import type { DiffRow, Difference, JsonDiff, JsonValue, Line } from '../../lib/jsonDiff';
import { locateJson } from '../../lib/jsonLocate';
import type { ComparePart, SideOrigin } from '../../store/compare';
import { TOOL_OF_TAG } from '../tools';

export type Parsed = { state: 'empty' } | { state: 'error'; message: string } | { state: 'ok'; value: JsonValue };

export function parseSide(text: string): Parsed {
  if (!text.trim()) return { state: 'empty' };
  try {
    return { state: 'ok', value: JSON.parse(text) as JsonValue };
  } catch (error) {
    return { state: 'error', message: error instanceof Error ? error.message : String(error) };
  }
}

/** The last part of a path, as a file is usually called. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** A side in the title: `#187`, a file's name, "pasted text", or "nothing" while empty. */
export function sideName(origin: SideOrigin, text: string): string {
  if (origin.kind === 'flow') return `#${origin.id}`;
  if (origin.kind === 'file') return baseName(origin.path);
  return text.trim() ? 'pasted text' : 'nothing yet';
}

/** A side's column caption: where its text came from, and whether it was edited since. */
export function sideCaption(origin: SideOrigin, edited: boolean): string {
  let caption: string;
  if (origin.kind === 'flow') caption = `#${origin.id} · ${origin.part === 'request' ? 'request' : 'answer'}`;
  else if (origin.kind === 'file') caption = `file · ${baseName(origin.path)}`;
  else caption = 'pasted text';
  return edited && origin.kind !== 'pasted' ? `${caption} · edited` : caption;
}

/** Whether a flow has a body of this kind that is worth comparing as JSON. */
export function hasJsonBody(flow: FlowSummary, part: ComparePart): boolean {
  if (part === 'request') return flow.requestSize > 0 && (flow.requestContentType ?? '').toLowerCase().includes('json');
  return flow.state === 'completed' && (flow.responseSize ?? 0) > 0 && (flow.responseContentType ?? '').toLowerCase().includes('json');
}

const clock = (epochMs: number) => {
  const d = new Date(epochMs);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, '0')).join(':');
};

/** `#187 GET api.shop.test/v1/cart · 12:02:40 · script`, as the side's picker lists a flow. */
export function flowOption(flow: FlowSummary): string {
  const tools = [...new Set(flow.tags.map((tag) => TOOL_OF_TAG[tag]))];
  return [`#${flow.id} ${flow.method} ${flow.host}${flow.path}`, clock(flow.startedAt), ...tools].join(' · ');
}

/** A path as shown: `flags.newCheckout` rather than `$.flags.newCheckout`; the root stays `$`. */
export function displayPath(path: string): string {
  if (path === '$') return '$';
  return path.startsWith('$.') ? path.slice(2) : path.slice(1);
}

/** One line's value in a few characters: a scalar as JSON, a container as `{…}` or `[…]`. */
export function lineValue(line: Line | null): string | null {
  if (!line) return null;
  const { token } = line;
  if (token.kind === 'scalar') return JSON.stringify(token.value);
  if (token.kind === 'empty') return token.bracket;
  return token.bracket === '{' || token.bracket === '}' ? '{…}' : '[…]';
}

/** What one difference was and became; null on the side where it does not exist. */
export function changeOf(diff: JsonDiff, difference: Difference): { from: string | null; to: string | null } {
  const row = diff.rows[difference.row];
  return { from: difference.kind === 'added' ? null : lineValue(row.left), to: difference.kind === 'removed' ? null : lineValue(row.right) };
}

/** A difference marked inside one side's text area. */
export interface TextMark {
  from: number;
  to: number;
  kind: Difference['kind'];
}

/**
 * Where the differences sit in one side's text, whatever its layout: a changed value is
 * marked on both sides, an added or removed one (with its member name) on its own side.
 */
export function textMarks(diff: JsonDiff, side: 'left' | 'right', text: string): TextMark[] {
  const located = locateJson(text);
  if (!located) return [];
  const marks: TextMark[] = [];
  for (const difference of diff.differences) {
    const path = side === 'left' ? difference.leftPath : difference.rightPath;
    const at = path === null ? undefined : located.get(path);
    if (!at) continue;
    const from = difference.kind === 'changed' ? at.from : at.keyFrom;
    if (at.to > from) marks.push({ from, to: at.to, kind: difference.kind });
  }
  return marks.sort((x, y) => x.from - y.from);
}

export function countKinds(diff: JsonDiff): { added: number; removed: number; changed: number } {
  const counts = { added: 0, removed: 0, changed: 0 };
  for (const d of diff.differences) counts[d.kind]++;
  return counts;
}

/** Unchanged lines kept around each difference when the rest is folded away. */
export const CONTEXT_LINES = 3;
/** A fold that would hide fewer lines than this is not worth the click. */
export const MIN_FOLD = 4;

export type Item = { kind: 'row'; row: number } | { kind: 'fold'; from: number; to: number };

/** What the list shows: every row, or long unchanged runs folded into one clickable line. */
export function buildItems(rows: DiffRow[], expanded: ReadonlySet<number>, showUnchanged: boolean): Item[] {
  const items: Item[] = [];
  const pushRows = (from: number, to: number) => {
    for (let k = from; k < to; k++) items.push({ kind: 'row', row: k });
  };
  if (showUnchanged) {
    pushRows(0, rows.length);
    return items;
  }
  let i = 0;
  while (i < rows.length) {
    if (rows[i].kind !== 'same') {
      items.push({ kind: 'row', row: i++ });
      continue;
    }
    let j = i;
    while (j < rows.length && rows[j].kind === 'same') j++;
    // Context only on the sides that face a difference.
    const from = i === 0 ? i : i + CONTEXT_LINES;
    const to = j === rows.length ? j : j - CONTEXT_LINES;
    if (to - from >= MIN_FOLD && !expanded.has(from)) {
      pushRows(i, from);
      items.push({ kind: 'fold', from, to });
      pushRows(to, j);
    } else {
      pushRows(i, j);
    }
    i = j;
  }
  return items;
}

/** The status bar's account of the comparison and the options it ran with. */
export function statusText(diff: JsonDiff | null, sortKeys: boolean, problem: string | null): string {
  if (!diff) return problem ?? 'nothing to compare yet';
  const n = diff.differences.length;
  return [n === 0 ? 'no differences' : `${n} ${n === 1 ? 'difference' : 'differences'}`, sortKeys ? 'keys sorted, member order ignored' : 'member order ignored', 'arrays lined up item by item'].join(' · ');
}
