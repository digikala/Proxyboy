// Structural comparison of two JSON documents, laid out as side-by-side rows.
//
// Objects are compared member by member (member order never counts as a difference).
// Arrays are aligned the way a text diff aligns lines: equal items anchor the alignment,
// and the items between anchors are paired by similarity, so one inserted item shows as
// one addition instead of shifting every item after it.

export type JsonScalar = null | boolean | number | string;
export type JsonValue = JsonScalar | JsonValue[] | { [key: string]: JsonValue };
type JsonObject = { [key: string]: JsonValue };

export type LineToken =
  | { kind: 'scalar'; value: JsonScalar }
  | { kind: 'open'; bracket: '{' | '[' }
  | { kind: 'close'; bracket: '}' | ']' }
  | { kind: 'empty'; bracket: '{}' | '[]' };

/** One line of a pretty-printed document. */
export interface Line {
  indent: number;
  /** Object member name, or null for array items, closing brackets and the root. */
  key: string | null;
  token: LineToken;
  comma: boolean;
}

export type RowKind = 'same' | 'added' | 'removed' | 'changed';

export interface DiffRow {
  kind: RowKind;
  /** Null where the line exists on the other side only. */
  left: Line | null;
  right: Line | null;
  /** Where the value on this row lives, e.g. $.items[2].name */
  path: string;
  /** Index into `differences`; -1 on unchanged rows. */
  diff: number;
}

export interface Difference {
  kind: 'added' | 'removed' | 'changed';
  path: string;
  /**
   * Where the value lives in each document, null on the side that lacks it. They differ from
   * `path` and from each other when array items were paired across different indexes.
   */
  leftPath: string | null;
  rightPath: string | null;
  /** Index of the first row that shows it. */
  row: number;
}

export interface JsonDiff {
  rows: DiffRow[];
  differences: Difference[];
}

export interface DiffOptions {
  /** Lay out object members alphabetically instead of in document order. */
  sortKeys: boolean;
}

/** Above this many cells (items left × items right) arrays are aligned by position only. */
const MAX_LCS_CELLS = 4_000_000;
/** Same for pairing the unequal items between two anchors, which costs more per cell. */
const MAX_GAP_CELLS = 250_000;

const isObject = (value: JsonValue): value is JsonObject => value !== null && typeof value === 'object' && !Array.isArray(value);
const hasOwn = (object: JsonObject, key: string) => Object.prototype.hasOwnProperty.call(object, key);
const IDENTIFIER = /^[A-Za-z_$][\w$]*$/;

export function memberPath(path: string, key: string): string {
  return IDENTIFIER.test(key) ? `${path}.${key}` : `${path}[${JSON.stringify(key)}]`;
}

const OPEN_OBJECT: LineToken = { kind: 'open', bracket: '{' };
const CLOSE_OBJECT: LineToken = { kind: 'close', bracket: '}' };
const OPEN_ARRAY: LineToken = { kind: 'open', bracket: '[' };
const CLOSE_ARRAY: LineToken = { kind: 'close', bracket: ']' };
const EMPTY_OBJECT: LineToken = { kind: 'empty', bracket: '{}' };
const EMPTY_ARRAY: LineToken = { kind: 'empty', bracket: '[]' };

/**
 * Member order for an object pair: the left document's order, with members found only
 * on the right slotted in where they appear there.
 */
function mergeKeys(left: string[], right: string[], sort: boolean): string[] {
  if (sort) return [...new Set([...left, ...right])].sort();
  const inLeft = new Set(left);
  const rightIndex = new Map(right.map((key, index) => [key, index]));
  const out: string[] = [];
  let next = 0;
  const flushRightOnly = (until: number) => {
    for (; next < until; next++) if (!inLeft.has(right[next])) out.push(right[next]);
  };
  for (const key of left) {
    const at = rightIndex.get(key);
    if (at !== undefined && at >= next) {
      flushRightOnly(at);
      next = at + 1;
    }
    out.push(key);
  }
  flushRightOnly(right.length);
  return out;
}

/** Text that is equal for equal values, whatever their member order. */
function canonicalizer() {
  const cache = new WeakMap<object, string>();
  const canonical = (value: JsonValue): string => {
    if (value === null || typeof value !== 'object') return JSON.stringify(value);
    const cached = cache.get(value);
    if (cached !== undefined) return cached;
    const text = Array.isArray(value)
      ? `[${value.map(canonical).join(',')}]`
      : `{${Object.keys(value)
          .sort()
          .map((key) => `${JSON.stringify(key)}:${canonical(value[key])}`)
          .join(',')}}`;
    cache.set(value, text);
    return text;
  };
  return canonical;
}

type ArrayStep = { kind: 'pair'; i: number; j: number } | { kind: 'del'; i: number } | { kind: 'ins'; j: number };

/** Longest common subsequence of a[a0..a1) and b[b0..b1), as index pairs. */
function lcsAnchors(a: number[], b: number[], a0: number, a1: number, b0: number, b1: number): [number, number][] {
  const n = a1 - a0;
  const m = b1 - b0;
  const width = m + 1;
  const table = new Uint32Array((n + 1) * width);
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      table[i * width + j] = a[a0 + i] === b[b0 + j] ? table[(i + 1) * width + j + 1] + 1 : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
    }
  }
  const anchors: [number, number][] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[a0 + i] === b[b0 + j]) {
      anchors.push([a0 + i, b0 + j]);
      i++;
      j++;
    } else if (table[(i + 1) * width + j] >= table[i * width + j + 1]) {
      i++;
    } else {
      j++;
    }
  }
  return anchors;
}

/**
 * Aligns two arrays. Every left item ends up in a `pair` or a `del`, every right item in
 * a `pair` or an `ins`, in document order.
 */
function alignArrays(left: JsonValue[], right: JsonValue[], canonical: (value: JsonValue) => string): ArrayStep[] {
  const ids = new Map<string, number>();
  const idOf = (value: JsonValue) => {
    const key = canonical(value);
    let id = ids.get(key);
    if (id === undefined) {
      id = ids.size;
      ids.set(key, id);
    }
    return id;
  };
  const a = left.map(idOf);
  const b = right.map(idOf);
  const anchors: [number, number][] = [];
  findAnchors(a, b, 0, a.length, 0, b.length, anchors);

  const steps: ArrayStep[] = [];
  let i = 0;
  let j = 0;
  for (const [ai, bj] of anchors) {
    pairGap(left, right, a, b, i, ai, j, bj, canonical, steps);
    steps.push({ kind: 'pair', i: ai, j: bj });
    i = ai + 1;
    j = bj + 1;
  }
  pairGap(left, right, a, b, i, a.length, j, b.length, canonical, steps);
  return steps;
}

/**
 * Equal items of a[a0..a1) and b[b0..b1) to align on, in order, appended to `out`.
 * Exact (longest common subsequence) when the range is small enough; otherwise items
 * that occur once on each side anchor the range first (as in a patience diff), and the
 * pieces between them are searched again.
 */
function findAnchors(a: number[], b: number[], a0: number, a1: number, b0: number, b1: number, out: [number, number][]) {
  // Equal runs at either end need no search.
  while (a0 < a1 && b0 < b1 && a[a0] === b[b0]) out.push([a0++, b0++]);
  let tail = 0;
  while (a1 - tail > a0 && b1 - tail > b0 && a[a1 - tail - 1] === b[b1 - tail - 1]) tail++;
  const n = a1 - tail - a0;
  const m = b1 - tail - b0;
  if (n > 0 && m > 0) {
    if (n * m <= MAX_LCS_CELLS) {
      for (const anchor of lcsAnchors(a, b, a0, a0 + n, b0, b0 + m)) out.push(anchor);
    } else {
      const unique = uniqueAnchors(a, b, a0, a0 + n, b0, b0 + m);
      let i = a0;
      let j = b0;
      for (const [ai, bj] of unique) {
        findAnchors(a, b, i, ai, j, bj, out);
        out.push([ai, bj]);
        i = ai + 1;
        j = bj + 1;
      }
      // Without unique items there is nothing to split on; the range stays one gap.
      if (unique.length > 0) findAnchors(a, b, i, a0 + n, j, b0 + m, out);
    }
  }
  for (let k = tail; k > 0; k--) out.push([a1 - k, b1 - k]);
}

/** Items that occur exactly once in each range, longest run that keeps the same order on both sides. */
function uniqueAnchors(a: number[], b: number[], a0: number, a1: number, b0: number, b1: number): [number, number][] {
  const count = (ids: number[], from: number, to: number) => {
    const seen = new Map<number, number>();
    for (let k = from; k < to; k++) seen.set(ids[k], seen.has(ids[k]) ? -1 : k);
    return seen;
  };
  const inA = count(a, a0, a1);
  const inB = count(b, b0, b1);
  const candidates: [number, number][] = [];
  for (let i = a0; i < a1; i++) {
    const j = inB.get(a[i]);
    if (inA.get(a[i]) === i && j !== undefined && j >= 0) candidates.push([i, j]);
  }
  // Longest increasing subsequence of the right-hand positions (patience sorting).
  const tops: number[] = [];
  const previous = new Int32Array(candidates.length);
  for (let k = 0; k < candidates.length; k++) {
    const j = candidates[k][1];
    let lo = 0;
    let hi = tops.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (candidates[tops[mid]][1] < j) lo = mid + 1;
      else hi = mid;
    }
    previous[k] = lo > 0 ? tops[lo - 1] : -1;
    tops[lo] = k;
  }
  const result: [number, number][] = [];
  for (let k = tops.length ? tops[tops.length - 1] : -1; k >= 0; k = previous[k]) result.push(candidates[k]);
  return result.reverse();
}

/** How alike two items are, from 0 (unrelated: shown as a removal and an addition) to 1 (equal). */
function similarity(x: JsonValue, y: JsonValue, canonical: (value: JsonValue) => string): number {
  if (isObject(x) && isObject(y)) {
    const xKeys = Object.keys(x);
    let shared = 0;
    let equal = 0;
    for (const key of xKeys) {
      if (!hasOwn(y, key)) continue;
      shared++;
      if (canonical(x[key]) === canonical(y[key])) equal++;
    }
    const union = xKeys.length + Object.keys(y).length - shared;
    // A member with the same name but another value still says the items are related.
    return union === 0 ? 1 : (equal + 0.3 * (shared - equal)) / union;
  }
  if (Array.isArray(x) && Array.isArray(y)) return 0.5;
  const xScalar = x === null || typeof x !== 'object';
  const yScalar = y === null || typeof y !== 'object';
  if (xScalar && yScalar) return typeof x === typeof y ? 0.5 : 0.4;
  return 0;
}

/**
 * Pairs the unequal items left[i0..i1) and right[j0..j1) that lie between two anchors,
 * keeping order and maximising the total similarity of the pairs.
 */
function pairGap(
  left: JsonValue[],
  right: JsonValue[],
  a: number[],
  b: number[],
  i0: number,
  i1: number,
  j0: number,
  j1: number,
  canonical: (value: JsonValue) => string,
  steps: ArrayStep[],
) {
  const p = i1 - i0;
  const q = j1 - j0;
  if (p === 0 || q === 0 || p * q > MAX_GAP_CELLS) {
    const paired = Math.min(p, q);
    for (let k = 0; k < paired; k++) steps.push({ kind: 'pair', i: i0 + k, j: j0 + k });
    for (let i = i0 + paired; i < i1; i++) steps.push({ kind: 'del', i });
    for (let j = j0 + paired; j < j1; j++) steps.push({ kind: 'ins', j });
    return;
  }
  const width = q + 1;
  const score = new Float64Array((p + 1) * width);
  const sims = new Float64Array(p * q);
  for (let i = 1; i <= p; i++) {
    for (let j = 1; j <= q; j++) {
      const sim = a[i0 + i - 1] === b[j0 + j - 1] ? 1 : similarity(left[i0 + i - 1], right[j0 + j - 1], canonical);
      sims[(i - 1) * q + j - 1] = sim;
      let best = Math.max(score[(i - 1) * width + j], score[i * width + j - 1]);
      if (sim > 0) best = Math.max(best, score[(i - 1) * width + j - 1] + sim);
      score[i * width + j] = best;
    }
  }
  const backwards: ArrayStep[] = [];
  let i = p;
  let j = q;
  while (i > 0 && j > 0) {
    const sim = sims[(i - 1) * q + j - 1];
    if (sim > 0 && score[i * width + j] === score[(i - 1) * width + j - 1] + sim) {
      backwards.push({ kind: 'pair', i: i0 + i - 1, j: j0 + j - 1 });
      i--;
      j--;
    } else if (score[(i - 1) * width + j] >= score[i * width + j - 1]) {
      backwards.push({ kind: 'del', i: i0 + i - 1 });
      i--;
    } else {
      backwards.push({ kind: 'ins', j: j0 + j - 1 });
      j--;
    }
  }
  for (; i > 0; i--) backwards.push({ kind: 'del', i: i0 + i - 1 });
  for (; j > 0; j--) backwards.push({ kind: 'ins', j: j0 + j - 1 });
  for (let k = backwards.length - 1; k >= 0; k--) steps.push(backwards[k]);
}

/** Pretty-printed lines of one value, two spaces per level as JSON.stringify(value, null, 2) would. */
function pushLines(value: JsonValue, key: string | null, indent: number, comma: boolean, sortKeys: boolean, out: Line[]) {
  if (Array.isArray(value)) {
    if (value.length === 0) {
      out.push({ indent, key, token: EMPTY_ARRAY, comma });
      return;
    }
    out.push({ indent, key, token: OPEN_ARRAY, comma: false });
    value.forEach((item, index) => pushLines(item, null, indent + 1, index < value.length - 1, sortKeys, out));
    out.push({ indent, key: null, token: CLOSE_ARRAY, comma });
  } else if (isObject(value)) {
    const keys = sortKeys ? Object.keys(value).sort() : Object.keys(value);
    if (keys.length === 0) {
      out.push({ indent, key, token: EMPTY_OBJECT, comma });
      return;
    }
    out.push({ indent, key, token: OPEN_OBJECT, comma: false });
    keys.forEach((member, index) => pushLines(value[member], member, indent + 1, index < keys.length - 1, sortKeys, out));
    out.push({ indent, key: null, token: CLOSE_OBJECT, comma });
  } else {
    out.push({ indent, key, token: { kind: 'scalar', value }, comma });
  }
}

export function diffJson(left: JsonValue, right: JsonValue, { sortKeys }: DiffOptions): JsonDiff {
  const rows: DiffRow[] = [];
  const differences: Difference[] = [];
  const canonical = canonicalizer();

  const same = (l: Line, r: Line, path: string) => rows.push({ kind: 'same', left: l, right: r, path, diff: -1 });

  /** A value present on one side only. */
  const oneSide = (value: JsonValue, key: string | null, indent: number, comma: boolean, path: string, sidePath: string, kind: 'added' | 'removed') => {
    const lines: Line[] = [];
    pushLines(value, key, indent, comma, sortKeys, lines);
    const diff = differences.push({ kind, path, leftPath: kind === 'removed' ? sidePath : null, rightPath: kind === 'added' ? sidePath : null, row: rows.length }) - 1;
    for (const line of lines) rows.push({ kind, left: kind === 'removed' ? line : null, right: kind === 'added' ? line : null, path, diff });
  };

  /** A value replaced by another one that cannot be compared member by member. */
  const replaced = (l: JsonValue, r: JsonValue, key: string | null, indent: number, leftComma: boolean, rightComma: boolean, path: string, rightPath: string) => {
    const a: Line[] = [];
    const b: Line[] = [];
    pushLines(l, key, indent, leftComma, sortKeys, a);
    pushLines(r, key, indent, rightComma, sortKeys, b);
    const diff = differences.push({ kind: 'changed', path, leftPath: path, rightPath, row: rows.length }) - 1;
    for (let k = 0; k < Math.max(a.length, b.length); k++) rows.push({ kind: 'changed', left: a[k] ?? null, right: b[k] ?? null, path, diff });
  };

  /** `path` is where the pair lives on the left, `rightPath` where it lives on the right. */
  const walk = (l: JsonValue, r: JsonValue, key: string | null, indent: number, leftComma: boolean, rightComma: boolean, path: string, rightPath: string) => {
    if (isObject(l) && isObject(r)) {
      const keys = mergeKeys(Object.keys(l), Object.keys(r), sortKeys);
      if (keys.length === 0) {
        same({ indent, key, token: EMPTY_OBJECT, comma: leftComma }, { indent, key, token: EMPTY_OBJECT, comma: rightComma }, path);
        return;
      }
      same({ indent, key, token: OPEN_OBJECT, comma: false }, { indent, key, token: OPEN_OBJECT, comma: false }, path);
      const lastLeft = keys.findLast((k) => hasOwn(l, k));
      const lastRight = keys.findLast((k) => hasOwn(r, k));
      for (const member of keys) {
        const childPath = memberPath(path, member);
        const childRight = memberPath(rightPath, member);
        const inLeft = hasOwn(l, member);
        const inRight = hasOwn(r, member);
        if (inLeft && inRight) walk(l[member], r[member], member, indent + 1, member !== lastLeft, member !== lastRight, childPath, childRight);
        else if (inLeft) oneSide(l[member], member, indent + 1, member !== lastLeft, childPath, childPath, 'removed');
        else oneSide(r[member], member, indent + 1, member !== lastRight, childPath, childRight, 'added');
      }
      same({ indent, key: null, token: CLOSE_OBJECT, comma: leftComma }, { indent, key: null, token: CLOSE_OBJECT, comma: rightComma }, path);
    } else if (Array.isArray(l) && Array.isArray(r)) {
      if (l.length === 0 && r.length === 0) {
        same({ indent, key, token: EMPTY_ARRAY, comma: leftComma }, { indent, key, token: EMPTY_ARRAY, comma: rightComma }, path);
        return;
      }
      same({ indent, key, token: OPEN_ARRAY, comma: false }, { indent, key, token: OPEN_ARRAY, comma: false }, path);
      for (const step of alignArrays(l, r, canonical)) {
        if (step.kind === 'pair') walk(l[step.i], r[step.j], null, indent + 1, step.i < l.length - 1, step.j < r.length - 1, `${path}[${step.i}]`, `${rightPath}[${step.j}]`);
        else if (step.kind === 'del') oneSide(l[step.i], null, indent + 1, step.i < l.length - 1, `${path}[${step.i}]`, `${path}[${step.i}]`, 'removed');
        else oneSide(r[step.j], null, indent + 1, step.j < r.length - 1, `${path}[${step.j}]`, `${rightPath}[${step.j}]`, 'added');
      }
      same({ indent, key: null, token: CLOSE_ARRAY, comma: leftComma }, { indent, key: null, token: CLOSE_ARRAY, comma: rightComma }, path);
    } else if (l === r) {
      same({ indent, key, token: { kind: 'scalar', value: l as JsonScalar }, comma: leftComma }, { indent, key, token: { kind: 'scalar', value: r as JsonScalar }, comma: rightComma }, path);
    } else {
      replaced(l, r, key, indent, leftComma, rightComma, path, rightPath);
    }
  };

  walk(left, right, null, 0, false, false, '$', '$');
  return { rows, differences };
}

/** A line as JSON text, for copying and for the hover title. */
export function lineText(line: Line): string {
  const key = line.key === null ? '' : `${JSON.stringify(line.key)}: `;
  const token = line.token.kind === 'scalar' ? JSON.stringify(line.token.value) : line.token.bracket;
  return `${'  '.repeat(line.indent)}${key}${token}${line.comma ? ',' : ''}`;
}

/**
 * The part of two strings that differs: the length of their common start and common end.
 * The ends never overlap, so `a.slice(start, a.length - end)` is the changed middle.
 */
export function changedSpan(a: string, b: string): { start: number; end: number } {
  const max = Math.min(a.length, b.length);
  let start = 0;
  while (start < max && a[start] === b[start]) start++;
  let end = 0;
  while (end < max - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  return { start, end };
}
