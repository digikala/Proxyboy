import { describe, expect, it } from 'vitest';
import { countMatching, suggestUrls } from './commandSuggest';
import type { FlowSummary } from './types';

let nextId = 1;
function flow(method: string, url: string, over: Partial<FlowSummary> = {}): FlowSummary {
  const u = new URL(url);
  return {
    id: nextId++,
    method,
    url,
    scheme: u.protocol.slice(0, -1),
    host: u.host,
    path: u.pathname + u.search,
    client: 'test',
    clientAddr: '127.0.0.1',
    status: 200,
    state: 'completed',
    startedAt: 0,
    durationMs: 10,
    requestSize: 0,
    responseSize: 0,
    requestContentType: null,
    responseContentType: null,
    httpVersion: 'HTTP/1.1',
    source: 'proxy',
    tags: [],
    ruleIds: [],
    isWebsocket: false,
    error: null,
    ...over,
  } as FlowSummary;
}

const get = (url: string, over?: Partial<FlowSummary>) => flow('GET', url, over);

describe('suggestUrls', () => {
  it('groups flows by method, host and path and ignores the query string', () => {
    const rows = suggestUrls([get('https://api.shop.test/v1/a?x=1'), get('https://api.shop.test/v1/a?x=2'), flow('POST', 'https://api.shop.test/v1/a')], '');
    expect(rows.map((r) => [r.method, r.label, r.count])).toEqual([
      ['GET', 'api.shop.test/v1/a', 2],
      ['POST', 'api.shop.test/v1/a', 1],
    ]);
    expect(rows.every((r) => !r.below)).toBe(true);
  });

  it('puts the most frequent first and breaks ties by label, then method', () => {
    const rows = suggestUrls([
      get('https://b.test/x'),
      get('https://a.test/x'),
      flow('POST', 'https://a.test/x'),
      get('https://c.test/x'),
      get('https://c.test/x'),
    ], '');
    expect(rows.map((r) => `${r.method} ${r.label}`)).toEqual(['GET c.test/x', 'GET a.test/x', 'POST a.test/x', 'GET b.test/x']);
  });

  it('returns at most limit groups, and the below row comes on top of that', () => {
    const flows = ['a', 'b', 'c', 'd'].map((p) => get(`https://api.test/${p}`));
    expect(suggestUrls(flows, '', 2)).toHaveLength(2);
    const rows = suggestUrls(flows, 'api.test', 2);
    expect(rows).toHaveLength(3);
    expect(rows[2].below).toBe(true);
    expect(suggestUrls(flows, '')).toHaveLength(4);
  });

  it('keeps groups containing the typed text, case-insensitively, and reports where it sits', () => {
    const rows = suggestUrls([get('https://api.shop.test/v1/promotions/banner'), get('https://api.shop.test/v1/cart')], 'API.shop.test/v1/PROM');
    const groups = rows.filter((r) => !r.below);
    expect(groups.map((r) => r.label)).toEqual(['api.shop.test/v1/promotions/banner']);
    expect(groups[0].typed).toEqual([0, 'api.shop.test/v1/prom'.length]);
    const mid = suggestUrls([get('https://api.shop.test/v1/cart')], 'v1').find((r) => !r.below)!;
    expect(mid.typed).toEqual([14, 16]);
  });

  it('has no typed range when nothing is typed', () => {
    const rows = suggestUrls([get('https://a.test/x')], '');
    expect(rows[0].typed).toBeNull();
  });

  it('ignores a scheme and a trailing star in the typed text', () => {
    const flows = [get('https://api.shop.test/v1/cart')];
    for (const typed of ['https://api.shop', 'http://api.shop', '*://api.shop', 'api.shop*', 'https://api.shop*']) {
      const group = suggestUrls(flows, typed).find((r) => !r.below);
      expect(group?.label, typed).toBe('api.shop.test/v1/cart');
      expect(group?.typed, typed).toEqual([0, 8]);
    }
  });

  it('builds the pattern from the scheme of the newest flow in the group', () => {
    const rows = suggestUrls([get('https://api.test/x?a=1'), get('http://api.test/x?a=2'), get('https://other.test/x')], 'api.test');
    expect(rows[0].pattern).toBe('http://api.test/x*');
    const older = suggestUrls([get('http://api.test/y', { id: 50 }), get('https://api.test/y', { id: 10 })], 'api.test');
    expect(older[0].pattern).toBe('http://api.test/y*');
  });

  it('adds an everything-below row with the count of flows the pattern would match', () => {
    const flows = [get('https://api.shop.test/v1/promotions/banner'), get('http://api.shop.test/v1/promotions/list?a=1'), flow('POST', 'https://api.shop.test/v1/promo'), get('https://api.shop.test/v1/cart')];
    const rows = suggestUrls(flows, 'api.shop.test/v1/promo');
    const below = rows[rows.length - 1];
    expect(below).toEqual({ method: 'ANY', label: 'api.shop.test/v1/promo*', typed: [0, 'api.shop.test/v1/promo'.length], pattern: 'api.shop.test/v1/promo*', count: 3, below: true });
    expect(rows.filter((r) => r.below)).toHaveLength(1);
  });

  it('keeps the typed scheme in the below pattern and puts exactly one star at the end', () => {
    const flows = [get('https://api.shop.test/v1/a'), get('http://api.shop.test/v1/b')];
    const https = suggestUrls(flows, 'https://api.shop.test/v1/').at(-1)!;
    expect(https.pattern).toBe('https://api.shop.test/v1/*');
    expect(https.label).toBe('api.shop.test/v1/*');
    expect(https.count).toBe(1);
    const starred = suggestUrls(flows, '*://api.shop.test/v1/**').at(-1)!;
    expect(starred.pattern).toBe('*://api.shop.test/v1/*');
    expect(starred.label).toBe('api.shop.test/v1/*');
    expect(starred.typed).toEqual([0, 'api.shop.test/v1/'.length]);
    expect(starred.count).toBe(2);
  });

  it('leaves the below row out when the input is empty or nothing matches', () => {
    const flows = [get('https://a.test/x')];
    expect(suggestUrls(flows, '').some((r) => r.below)).toBe(false);
    expect(suggestUrls(flows, 'zzz')).toEqual([]);
    // A bare scheme is still empty text: every group, no below row.
    expect(suggestUrls(flows, 'https://').map((r) => r.below)).toEqual([false]);
  });
});

describe('countMatching', () => {
  const flows = [get('https://api.test/v1/a'), get('http://api.test/v1/b'), flow('POST', 'https://api.test/v1/a'), get('https://other.test/v1/a')];

  it('matches both schemes when the pattern has none', () => {
    expect(countMatching(flows, 'api.test/v1/*')).toBe(3);
    expect(countMatching(flows, '*://api.test/v1/*')).toBe(3);
  });

  it('respects a scheme in the pattern', () => {
    expect(countMatching(flows, 'https://api.test/v1/*')).toBe(2);
    expect(countMatching(flows, 'http://api.test/v1/*')).toBe(1);
  });

  it('filters by method, case-insensitively', () => {
    expect(countMatching(flows, 'api.test/v1/*', 'POST')).toBe(1);
    expect(countMatching(flows, 'api.test/v1/*', 'get')).toBe(2);
  });

  it('treats null, undefined, empty and ANY as every method', () => {
    for (const method of [null, undefined, '', 'ANY', 'any']) expect(countMatching(flows, 'api.test/v1/*', method)).toBe(3);
  });

  it('matches nothing for an empty pattern', () => {
    expect(countMatching(flows, '')).toBe(0);
  });

  it('anchors a pattern without a trailing star', () => {
    expect(countMatching(flows, 'api.test/v1/a')).toBe(2);
  });
});
