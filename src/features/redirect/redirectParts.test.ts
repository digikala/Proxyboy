import { describe, expect, it } from 'vitest';
import type { RedirectRule, Matcher } from '../../lib/types';
import { arrivesAs, diffUrl, normalizeRedirect, redirectProblem } from './redirectParts';

const matcher = (url: string, over: Partial<Matcher> = {}): Matcher => ({ url, method: 'ANY', mode: 'wildcard', includeSubpaths: false, ...over });

function rule(over: Partial<RedirectRule> = {}): RedirectRule {
  return { id: 'r', name: 'Untitled', enabled: true, matcher: matcher('https://a.test/*'), toScheme: '', toHost: '', toPort: null, toPath: '', toQuery: '', preserveHost: false, ...over };
}

describe('arrivesAs', () => {
  it('reads a wildcard address, with the port of its scheme and any query', () => {
    expect(arrivesAs(matcher('https://search.shop.test/v2/*'))).toEqual({ scheme: 'https', host: 'search.shop.test', port: '443', path: '/v2/*', query: '*' });
  });

  it('gives no single scheme or port to a pattern for both', () => {
    expect(arrivesAs(matcher('*://api.test/v1/*'))).toEqual({ scheme: 'http or https', host: 'api.test', port: null, path: '/v1/*', query: '*' });
    expect(arrivesAs(matcher('api.test/v1/*'))).toEqual({ scheme: 'http or https', host: 'api.test', port: null, path: '/v1/*', query: '*' });
  });

  it('takes a port and a query written in the pattern', () => {
    expect(arrivesAs(matcher('http://localhost:8080/x?debug=1', { mode: 'exact' }))).toEqual({ scheme: 'http', host: 'localhost', port: '8080', path: '/x', query: 'debug=1' });
    expect(arrivesAs(matcher('http://[::1]:8080/x'))).toMatchObject({ host: '[::1]', port: '8080', query: 'none' });
  });

  it('has no query without a wildcard, unless everything below the path counts', () => {
    expect(arrivesAs(matcher('*/collect'))?.query).toBe('none');
    expect(arrivesAs(matcher('https://a.test/v1', { includeSubpaths: true }))?.query).toBe('*');
    expect(arrivesAs(matcher('https://a.test'))?.path).toBe('/');
  });

  it('says nothing for a regex or a pattern without a host', () => {
    expect(arrivesAs(matcher('^https://a', { mode: 'regex' }))).toBeNull();
    expect(arrivesAs(matcher('/only/a/path'))).toBeNull();
    expect(arrivesAs(matcher(' '))).toBeNull();
  });
});

describe('normalizeRedirect and redirectProblem', () => {
  it('splits a URL in the host field and trims the rest', () => {
    expect(normalizeRedirect(rule({ toHost: ' https://stage.test:8443/api?x=1 ', toScheme: ' HTTP ' }))).toMatchObject({ toScheme: 'http', toHost: 'stage.test', toPort: 8443, toPath: '/api', toQuery: 'x=1' });
    expect(normalizeRedirect(rule({ toQuery: '?a=1 ' })).toQuery).toBe('a=1');
  });

  it('wants a match, one field, a known scheme and a real port', () => {
    expect(redirectProblem(rule({ matcher: matcher(''), toHost: 'x' }))).toMatch(/URL/);
    expect(redirectProblem(rule())).toMatch(/at least one/);
    expect(redirectProblem(rule({ toScheme: 'ftp' }))).toMatch(/http or https/);
    expect(redirectProblem(rule({ toPort: 0 }))).toMatch(/1 to 65535/);
    expect(redirectProblem(rule({ toHost: 'https://stage.test' }))).toBeNull();
    expect(redirectProblem(rule({ toPort: 3000 }))).toBeNull();
  });
});

describe('diffUrl', () => {
  it('marks the parts of the new address that differ', () => {
    expect(diffUrl('https://search.shop.test/v2/suggest?q=lapt', 'http://localhost:3000/v2/suggest?q=lapt')).toEqual([
      { text: 'http', changed: true },
      { text: '://', changed: false },
      { text: 'localhost:3000', changed: true },
      { text: '/v2/suggest', changed: false },
      { text: '?q=lapt', changed: false },
    ]);
  });

  it('marks a new path or query, and a query that went away is no segment', () => {
    expect(diffUrl('https://a.test/v1/x?q=1', 'https://a.test/v2/x?debug=1').map((s) => s.changed)).toEqual([false, false, false, true, true]);
    expect(diffUrl('https://a.test/x?q=1', 'https://a.test/x').map((s) => s.text)).toEqual(['https', '://', 'a.test', '/x']);
  });
});
