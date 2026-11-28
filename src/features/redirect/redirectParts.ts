import type { RedirectRule, Matcher } from '../../lib/types';
import { splitHostUrl } from '../drafts';

/** The five parts of an address a redirect can change, in the order the screen lists them. */
export const PARTS = ['scheme', 'host', 'port', 'path', 'query'] as const;
export type Part = (typeof PARTS)[number];

/** What a part of the matched requests looks like, as text; null when the match does not say. */
export type ArrivesAs = Record<Part, string | null>;

const DEFAULT_PORT: Record<string, string> = { http: '80', https: '443' };

/**
 * Reads the parts of the requests a rule takes from its match, for the "arrives as"
 * column: `https://search.shop.test/v2/*` arrives as https, search.shop.test, 443, /v2/*
 * and any query. Null when the match is not an address (a regex, or no host).
 */
export function arrivesAs(matcher: Matcher): ArrivesAs | null {
  const pattern = matcher.url.trim();
  if (!pattern || matcher.mode === 'regex') return null;

  // A pattern without a scheme applies to http and https alike, as the engine reads it.
  const at = pattern.indexOf('://');
  const rawScheme = at >= 0 ? pattern.slice(0, at).toLowerCase() : '*';
  const rest = at >= 0 ? pattern.slice(at + 3) : pattern;

  const end = rest.search(/[/?#]/);
  const authority = end >= 0 ? rest.slice(0, end) : rest;
  const tail = end >= 0 ? rest.slice(end) : '';
  if (!authority) return null;

  // An IPv6 address in brackets has colons of its own; a port follows the closing bracket.
  const split = /^(\[[^\]]*\])(?::(\d+))?$/.exec(authority) ?? /^(.*?)(?::(\d+))?$/.exec(authority)!;
  const host = split[1];
  const explicitPort = split[2] ?? null;

  const anyScheme = rawScheme === '*' || rawScheme === '';
  const scheme = anyScheme ? 'http or https' : rawScheme;
  const port = explicitPort ?? (anyScheme ? null : (DEFAULT_PORT[rawScheme] ?? null));

  const q = tail.indexOf('?');
  const pathPart = q >= 0 ? tail.slice(0, q) : tail;
  const queryPart = q >= 0 ? tail.slice(q + 1) : null;
  const path = pathPart || '/';
  // With no query in the pattern, a wildcard in the path (it runs over the "?" too), or everything below it, takes any query.
  const anyQuery = matcher.includeSubpaths || (matcher.mode === 'wildcard' && pathPart.includes('*'));
  const query = queryPart !== null ? queryPart || 'none' : anyQuery ? '*' : 'none';

  return { scheme, host, port, path, query };
}

/** The draft as it would be saved: a URL in the host field split over the empty fields, and the fields trimmed. */
export function normalizeRedirect(rule: RedirectRule): RedirectRule {
  const split = splitHostUrl(rule);
  return {
    ...split,
    toScheme: split.toScheme.trim().toLowerCase(),
    toHost: split.toHost.trim(),
    toPath: split.toPath.trim(),
    toQuery: split.toQuery.trim().replace(/^\?/, ''),
  };
}

/** Why a redirect cannot be saved, in a sentence; null when it can. */
export function redirectProblem(draft: RedirectRule): string | null {
  const rule = normalizeRedirect(draft);
  if (!rule.matcher.url.trim()) return 'Enter the URL this redirect should match';
  if (!rule.toScheme && !rule.toHost && rule.toPort === null && !rule.toPath && !rule.toQuery) return 'Fill at least one "leaves as" field';
  if (rule.toScheme && rule.toScheme !== 'http' && rule.toScheme !== 'https') return 'The scheme can be http or https, or empty to keep it';
  if (rule.toPort !== null && (rule.toPort < 1 || rule.toPort > 65535)) return 'The port is a number from 1 to 65535, or empty';
  return null;
}

/** One piece of an address, and whether it differs from the same piece of the other address. */
export interface Segment {
  text: string;
  changed: boolean;
}

interface Pieces {
  scheme: string;
  authority: string;
  path: string;
  query: string;
}

function pieces(url: string): Pieces {
  const at = url.indexOf('://');
  const scheme = at >= 0 ? url.slice(0, at) : '';
  const rest = at >= 0 ? url.slice(at + 3) : url;
  const end = rest.search(/[/?#]/);
  const authority = end >= 0 ? rest.slice(0, end) : rest;
  const tail = end >= 0 ? rest.slice(end) : '';
  const q = tail.search(/[?#]/);
  return { scheme, authority, path: q >= 0 ? tail.slice(0, q) : tail, query: q >= 0 ? tail.slice(q) : '' };
}

/**
 * `sent` cut into scheme, host and port, path and query, each marked where it differs
 * from the same part of `asked`. The text is `sent` exactly as given.
 */
export function diffUrl(asked: string, sent: string): Segment[] {
  const a = pieces(asked);
  const b = pieces(sent);
  const segments: Segment[] = [];
  if (b.scheme) segments.push({ text: b.scheme, changed: b.scheme.toLowerCase() !== a.scheme.toLowerCase() }, { text: '://', changed: false });
  segments.push({ text: b.authority, changed: b.authority.toLowerCase() !== a.authority.toLowerCase() });
  if (b.path) segments.push({ text: b.path, changed: b.path !== a.path });
  if (b.query) segments.push({ text: b.query, changed: b.query !== a.query });
  return segments.filter((segment) => segment.text !== '');
}
