import { describe, expect, it } from 'vitest';
import { flowType, matchesUrl, shortType } from './filters';
import type { FlowSummary } from './types';

function flow(over: Partial<FlowSummary> = {}): FlowSummary {
  return {
    id: 1,
    method: 'GET',
    url: 'https://a.test/x',
    scheme: 'https',
    host: 'a.test',
    path: '/x',
    client: 'test',
    clientAddr: '127.0.0.1',
    status: 200,
    state: 'completed',
    startedAt: 0,
    durationMs: 1,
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

describe('matchesUrl scheme wildcard', () => {
  it('lets *:// match http and https and nothing else', () => {
    const p = '*://api.example.com/v1/*';
    expect(matchesUrl(p, 'wildcard', false, 'https://api.example.com/v1/users')).toBe(true);
    expect(matchesUrl(p, 'wildcard', false, 'http://api.example.com/v1/users')).toBe(true);
    expect(matchesUrl(p, 'wildcard', false, 'https://other.example.com/v1/users')).toBe(false);
    expect(matchesUrl(p, 'wildcard', false, 'https://api.example.com/v2/x')).toBe(false);
  });

  it('gives the same answers when the pattern is written without a scheme', () => {
    const p = 'api.example.com/v1/*';
    expect(matchesUrl(p, 'wildcard', false, 'https://api.example.com/v1/users')).toBe(true);
    expect(matchesUrl(p, 'wildcard', false, 'http://api.example.com/v1/users')).toBe(true);
    expect(matchesUrl(p, 'wildcard', false, 'https://other.example.com/v1/users')).toBe(false);
    expect(matchesUrl(p, 'wildcard', false, 'https://api.example.com/v2/x')).toBe(false);
  });

  it('extends to subpaths but not to a longer sibling name', () => {
    const p = '*://api.example.com/v1';
    expect(matchesUrl(p, 'wildcard', true, 'https://api.example.com/v1')).toBe(true);
    expect(matchesUrl(p, 'wildcard', true, 'http://api.example.com/v1/users')).toBe(true);
    expect(matchesUrl(p, 'wildcard', true, 'https://api.example.com/v10')).toBe(false);
  });

  it('matches nothing for an empty pattern', () => {
    expect(matchesUrl('', 'wildcard', false, 'https://a.test/')).toBe(false);
  });
});

describe('flowType', () => {
  it('groups by response content type', () => {
    expect(flowType(flow({ responseContentType: 'application/json; charset=utf-8' }))).toBe('json');
    expect(flowType(flow({ responseContentType: 'text/html' }))).toBe('document');
    expect(flowType(flow({ responseContentType: 'image/webp' }))).toBe('media');
    expect(flowType(flow({ responseContentType: null }))).toBe('other');
  });
});

describe('shortType', () => {
  it('names json, html, js and css', () => {
    expect(shortType(flow({ responseContentType: 'application/json; charset=utf-8' }))).toBe('json');
    expect(shortType(flow({ responseContentType: 'text/html; charset=utf-8' }))).toBe('html');
    expect(shortType(flow({ responseContentType: 'application/javascript' }))).toBe('js');
    expect(shortType(flow({ responseContentType: 'text/css' }))).toBe('css');
  });

  it('names the format of an image', () => {
    expect(shortType(flow({ responseContentType: 'image/webp' }))).toBe('webp');
    expect(shortType(flow({ responseContentType: 'image/svg+xml' }))).toBe('svg');
    expect(shortType(flow({ responseContentType: 'image/jpeg' }))).toBe('jpg');
  });

  it('says none for a completed flow without a content type', () => {
    expect(shortType(flow({ responseContentType: null }))).toBe('none');
  });

  it('is empty while the flow is pending', () => {
    expect(shortType(flow({ state: 'pending', responseContentType: null }))).toBe('');
  });

  it('says ws for a WebSocket flow', () => {
    expect(shortType(flow({ isWebsocket: true, responseContentType: null }))).toBe('ws');
  });
});
