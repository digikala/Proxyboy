import { describe, expect, it } from 'vitest';
import { diffJson, type JsonValue } from '../../lib/jsonDiff';
import type { FlowSummary } from '../../lib/types';
import { flowSource, originOf } from '../../store/compare';
import { baseName, buildItems, changeOf, countKinds, displayPath, flowOption, hasJsonBody, parseSide, sideCaption, sideName, statusText, textMarks } from './diffParts';
import { locateJson } from '../../lib/jsonLocate';

function flow(over: Partial<FlowSummary> = {}): FlowSummary {
  return {
    id: 187,
    method: 'GET',
    url: 'https://api.shop.test/v1/cart',
    scheme: 'https',
    host: 'api.shop.test',
    path: '/v1/cart',
    client: 'Safari',
    clientAddr: '127.0.0.1:5000',
    status: 200,
    state: 'completed',
    startedAt: new Date(2026, 10, 25, 12, 2, 40).getTime(),
    durationMs: 12,
    requestSize: 0,
    responseSize: 120,
    requestContentType: null,
    responseContentType: 'application/json; charset=utf-8',
    httpVersion: 'HTTP/1.1',
    source: 'proxy',
    tags: [],
    ruleIds: [],
    isWebsocket: false,
    error: null,
    ...over,
  } as FlowSummary;
}

const before: JsonValue = { id: 'c', items: [{ sku: 'a' }], flags: { newCheckout: false, legacyCoupons: true } };
const after: JsonValue = { id: 'c', items: [{ sku: 'a' }, { sku: 'b', gift: true }], flags: { newCheckout: true } };

describe('originOf', () => {
  it('reads a flow side as flowActions and the screen write it', () => {
    expect(originOf(flowSource('response', { id: 12, method: 'GET', url: 'https://a.test/x' }))).toEqual({ kind: 'flow', id: 12, part: 'response' });
    expect(originOf('Request #3 · POST https://a.test/')).toEqual({ kind: 'flow', id: 3, part: 'request' });
  });
  it('takes any other source for a file, and none for pasted text', () => {
    expect(originOf('/Users/me/a.json')).toEqual({ kind: 'file', path: '/Users/me/a.json' });
    expect(originOf('')).toEqual({ kind: 'pasted' });
  });
});

describe('naming the sides', () => {
  it('names a flow by its id, a file by its name, and text by what it is', () => {
    expect(sideName({ kind: 'flow', id: 187, part: 'response' }, '{}')).toBe('#187');
    expect(sideName({ kind: 'file', path: '/tmp/mocks/cart.json' }, '{}')).toBe('cart.json');
    expect(sideName({ kind: 'pasted' }, '{}')).toBe('pasted text');
    expect(sideName({ kind: 'pasted' }, '  ')).toBe('nothing yet');
    expect(baseName('C:\\x\\y.json')).toBe('y.json');
  });
  it('says in the caption which body it is, and when it was edited', () => {
    expect(sideCaption({ kind: 'flow', id: 9, part: 'request' }, false)).toBe('#9 · request');
    expect(sideCaption({ kind: 'flow', id: 9, part: 'response' }, true)).toBe('#9 · answer · edited');
    expect(sideCaption({ kind: 'pasted' }, true)).toBe('pasted text');
  });
});

describe('the flows a side can come from', () => {
  it('lists a flow as drawn, with the tools that touched it', () => {
    expect(flowOption(flow())).toBe('#187 GET api.shop.test/v1/cart · 12:02:40');
    expect(flowOption(flow({ tags: ['script'] }))).toBe('#187 GET api.shop.test/v1/cart · 12:02:40 · script');
  });
  it('keeps only flows with a JSON body of the chosen kind', () => {
    expect(hasJsonBody(flow(), 'response')).toBe(true);
    expect(hasJsonBody(flow({ state: 'pending' as FlowSummary['state'] }), 'response')).toBe(false);
    expect(hasJsonBody(flow({ responseContentType: 'text/html' }), 'response')).toBe(false);
    expect(hasJsonBody(flow(), 'request')).toBe(false);
    expect(hasJsonBody(flow({ requestSize: 10, requestContentType: 'application/json' }), 'request')).toBe(true);
  });
});

describe('a difference', () => {
  const diff = diffJson(before, after, { sortKeys: false });
  it('counts each kind', () => {
    expect(countKinds(diff)).toEqual({ added: 1, removed: 1, changed: 1 });
  });
  it('says what it was and became', () => {
    const changed = diff.differences.find((d) => d.kind === 'changed')!;
    expect(displayPath(changed.path)).toBe('flags.newCheckout');
    expect(changeOf(diff, changed)).toEqual({ from: 'false', to: 'true' });
    const added = diff.differences.find((d) => d.kind === 'added')!;
    expect(changeOf(diff, added)).toEqual({ from: null, to: '{…}' });
    const removed = diff.differences.find((d) => d.kind === 'removed')!;
    expect(changeOf(diff, removed)).toEqual({ from: 'true', to: null });
  });
  it('shows the root and array paths without the dollar sign that leads them', () => {
    expect(displayPath('$')).toBe('$');
    expect(displayPath('$[2].name')).toBe('[2].name');
  });
});

describe('buildItems', () => {
  const long: Record<string, JsonValue> = Object.fromEntries(Array.from({ length: 20 }, (_, i) => [`k${i}`, i]));
  const diff = diffJson(long, { ...long, k19: 'x' }, { sortKeys: false });
  it('folds a long unchanged run, keeping context next to the difference', () => {
    const items = buildItems(diff.rows, new Set(), false);
    expect(items[0]).toEqual({ kind: 'fold', from: 0, to: 17 });
    expect(items.filter((i) => i.kind === 'row')).toHaveLength(diff.rows.length - 17);
  });
  it('shows every row when asked, or when the fold was opened', () => {
    expect(buildItems(diff.rows, new Set(), true)).toHaveLength(diff.rows.length);
    expect(buildItems(diff.rows, new Set([0]), false)).toHaveLength(diff.rows.length);
  });
});

describe('statusText', () => {
  it('counts the differences and names the options', () => {
    const diff = diffJson(before, after, { sortKeys: false });
    expect(statusText(diff, false, null)).toBe('3 differences · member order ignored · arrays lined up item by item');
    expect(statusText(diff, true, null)).toBe('3 differences · keys sorted, member order ignored · arrays lined up item by item');
    expect(statusText(null, false, 'the left side is not valid JSON')).toBe('the left side is not valid JSON');
  });
  it('parses a side into one of three states', () => {
    expect(parseSide(' ')).toEqual({ state: 'empty' });
    expect(parseSide('{').state).toBe('error');
    expect(parseSide('[1]')).toEqual({ state: 'ok', value: [1] });
  });
});

describe('locateJson', () => {
  it('finds every value, with the member name it sits under', () => {
    const text = '{"a": [1, {"b c": "x"}], "d": null}';
    const at = locateJson(text)!;
    const slice = (path: string) => text.slice(at.get(path)!.from, at.get(path)!.to);
    expect(slice('$')).toBe(text);
    expect(slice('$.a')).toBe('[1, {"b c": "x"}]');
    expect(slice('$.a[1]["b c"]')).toBe('"x"');
    expect(slice('$.d')).toBe('null');
    expect(text.slice(at.get('$.d')!.keyFrom, at.get('$.d')!.to)).toBe('"d": null');
    expect(at.get('$.a[0]')!.keyFrom).toBe(at.get('$.a[0]')!.from);
  });
  it('reads escaped quotes in strings and names', () => {
    const at = locateJson('{"q\\"": "a\\"b"}')!;
    expect(at.has('$["q\\""]')).toBe(true);
  });
  it('gives up on text that is not one JSON value', () => {
    expect(locateJson('{"a": 1')).toBeNull();
    expect(locateJson('1 2')).toBeNull();
  });
});

describe('textMarks', () => {
  const left = '{"name":"Alice","age":30,"tags":["a","b"],"gone":1}';
  const right = '{\n  "name": "Alice",\n  "age": 31,\n  "tags": ["x", "a", "c"],\n  "active": true\n}';
  const diff = diffJson(JSON.parse(left), JSON.parse(right), { sortKeys: false });
  const texts = (side: 'left' | 'right', text: string) => textMarks(diff, side, text).map((m) => `${m.kind}:${text.slice(m.from, m.to)}`);
  it('marks changed values on both sides and the rest on their own side, whatever the layout', () => {
    expect(texts('left', left)).toEqual(['changed:30', 'changed:"b"', 'removed:"gone":1']);
    expect(texts('right', right)).toEqual(['changed:31', 'added:"x"', 'changed:"c"', 'added:"active": true']);
  });
  it('follows array items paired across different indexes', () => {
    const changed = diff.differences.find((d) => d.leftPath === '$.tags[1]')!;
    expect(changed.rightPath).toBe('$.tags[2]');
  });
});
