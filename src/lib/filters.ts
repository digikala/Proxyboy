import type { FlowSummary, SearchScope } from './types';

export type ProtocolFilter = 'all' | 'http' | 'https' | 'websocket';
export type TypeFilter = 'json' | 'form' | 'xml' | 'js' | 'css' | 'graphql' | 'document' | 'media' | 'other';
export type StatusFilter = '1xx' | '2xx' | '3xx' | '4xx' | '5xx';

export const PROTOCOL_FILTERS: { id: ProtocolFilter; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'http', label: 'HTTP' },
  { id: 'https', label: 'HTTPS' },
  { id: 'websocket', label: 'WebSocket' },
];

export const TYPE_FILTERS: { id: TypeFilter; label: string }[] = [
  { id: 'json', label: 'JSON' },
  { id: 'form', label: 'Form' },
  { id: 'xml', label: 'XML' },
  { id: 'js', label: 'JS' },
  { id: 'css', label: 'CSS' },
  { id: 'graphql', label: 'GraphQL' },
  { id: 'document', label: 'Document' },
  { id: 'media', label: 'Media' },
  { id: 'other', label: 'Other' },
];

export const STATUS_FILTERS: StatusFilter[] = ['1xx', '2xx', '3xx', '4xx', '5xx'];

/** Fields answered from the flow table itself. */
export type QuickField = 'url' | 'host' | 'path' | 'method' | 'status' | 'client';
/** Quick fields, plus full-text search of headers and bodies, which the engine runs. */
export type TextField = QuickField | SearchScope;

const DEEP_FIELDS: readonly string[] = ['any', 'requestHeader', 'responseHeader', 'requestBody', 'responseBody'] satisfies SearchScope[];

export function isDeepField(field: TextField): field is SearchScope {
  return DEEP_FIELDS.includes(field);
}
export type TextOp = 'contains' | 'notContains' | 'equals' | 'startsWith' | 'endsWith' | 'regex';

export const TEXT_FIELDS: { id: TextField; label: string }[] = [
  { id: 'url', label: 'URL' },
  { id: 'host', label: 'Host' },
  { id: 'path', label: 'Path' },
  { id: 'method', label: 'Method' },
  { id: 'status', label: 'Status' },
  { id: 'client', label: 'Client' },
];

/** Shown as a second group in the field menu. */
export const DEEP_TEXT_FIELDS: { id: SearchScope; label: string }[] = [
  { id: 'any', label: 'Anywhere' },
  { id: 'requestHeader', label: 'Request header' },
  { id: 'responseHeader', label: 'Response header' },
  { id: 'requestBody', label: 'Request body' },
  { id: 'responseBody', label: 'Response body' },
];

export const TEXT_OPS: { id: TextOp; label: string }[] = [
  { id: 'contains', label: 'Contains' },
  { id: 'notContains', label: 'Not contains' },
  { id: 'equals', label: 'Equals' },
  { id: 'startsWith', label: 'Starts with' },
  { id: 'endsWith', label: 'Ends with' },
  { id: 'regex', label: 'Regex' },
];

export interface TextFilter {
  enabled: boolean;
  field: TextField;
  op: TextOp;
  text: string;
}

/** Sources column selection: narrows the table to a client and/or host. */
export interface Scope {
  client: string | null;
  host: string | null;
  pinnedOnly: boolean;
}

export interface FilterState {
  protocol: ProtocolFilter;
  types: TypeFilter[];
  statuses: StatusFilter[];
  text: TextFilter;
  scope: Scope;
}

export const EMPTY_SCOPE: Scope = { client: null, host: null, pinnedOnly: false };

export function flowType(flow: FlowSummary): TypeFilter {
  const res = (flow.responseContentType ?? '').toLowerCase();
  const req = (flow.requestContentType ?? '').toLowerCase();
  if (/\/graphql\b/.test(flow.path)) return 'graphql';
  if (res.includes('json')) return 'json';
  if (res.includes('html')) return 'document';
  if (res.includes('xml')) return 'xml';
  if (res.includes('javascript') || res.includes('ecmascript')) return 'js';
  if (res.includes('css')) return 'css';
  if (res.startsWith('image/') || res.startsWith('video/') || res.startsWith('audio/') || res.startsWith('font/')) return 'media';
  if (req.includes('x-www-form-urlencoded') || req.includes('multipart/form-data')) return 'form';
  return 'other';
}

/** Media and font subtypes that are better known by a shorter name. */
const SHORT_SUBTYPES: Record<string, string> = { jpeg: 'jpg', 'svg+xml': 'svg', 'x-icon': 'ico', 'vnd.microsoft.icon': 'ico', mpeg: 'mp3', quicktime: 'mov' };

/**
 * What a flow answered with, in a word for the TYPE column: json, html, js, webp, none.
 * The same grouping as `flowType`, but naming the format where the group is wide.
 */
export function shortType(flow: FlowSummary): string {
  if (flow.isWebsocket) return 'ws';
  if (flow.state !== 'completed') return '';
  const type = (flow.responseContentType ?? '').split(';')[0].trim().toLowerCase();
  if (!type) return 'none';
  const subtype = type.slice(type.indexOf('/') + 1);
  switch (flowType({ ...flow, path: '', requestContentType: null })) {
    case 'json':
      return 'json';
    case 'document':
      return 'html';
    case 'xml':
      return type.startsWith('image/') ? 'svg' : 'xml';
    case 'js':
      return 'js';
    case 'css':
      return 'css';
    case 'media':
      return SHORT_SUBTYPES[subtype] ?? subtype.replace(/^x-/, '');
    default:
      break;
  }
  if (type.includes('x-www-form-urlencoded') || type.startsWith('multipart/')) return 'form';
  if (type === 'text/plain') return 'text';
  if (type === 'application/octet-stream') return 'bin';
  // "application/x-protobuf" reads as protobuf, "application/vnd.mapbox-vector-tile" as its last word.
  return subtype.replace(/^(x-|vnd\.)/, '').split(/[.+-]/).pop() || subtype;
}

function fieldValue(flow: FlowSummary, field: QuickField): string {
  switch (field) {
    case 'url':
      return flow.url;
    case 'host':
      return flow.host;
    case 'path':
      return flow.path;
    case 'method':
      return flow.method;
    case 'status':
      return flow.status === null ? '' : String(flow.status);
    case 'client':
      return flow.client;
  }
}

/** Builds a predicate once per filter change so the per-row check stays cheap. */
export function buildPredicate(
  filter: FilterState,
  pinnedHosts: ReadonlySet<string>,
  /** Result of the engine's full-text search for the current text filter; null while it has not answered. */
  deepMatches: ReadonlySet<number> | null = null,
): (flow: FlowSummary) => boolean {
  const checks: ((flow: FlowSummary) => boolean)[] = [];
  const { scope, protocol, types, statuses, text } = filter;

  if (scope.pinnedOnly) checks.push((f) => pinnedHosts.has(f.host));
  if (scope.client !== null) checks.push((f) => f.client === scope.client);
  if (scope.host !== null) checks.push((f) => f.host === scope.host);

  if (protocol === 'websocket') checks.push((f) => f.isWebsocket);
  else if (protocol !== 'all') checks.push((f) => f.scheme === protocol);

  if (types.length) {
    const set = new Set(types);
    checks.push((f) => set.has(flowType(f)));
  }
  if (statuses.length) {
    const set = new Set(statuses.map((s) => Number(s[0])));
    checks.push((f) => f.status !== null && set.has(Math.floor(f.status / 100)));
  }

  const field = text.field;
  if (text.enabled && text.text.trim() && isDeepField(field)) {
    // Bodies and headers are not in the list data: the engine searched them and gave back ids.
    const wanted = text.op !== 'notContains';
    checks.push((f) => (deepMatches?.has(f.id) ?? false) === wanted);
  } else if (text.enabled && text.text.trim() && !isDeepField(field)) {
    const needle = text.text.trim().toLowerCase();
    let regex: RegExp | null = null;
    if (text.op === 'regex') {
      try {
        regex = new RegExp(text.text.trim(), 'i');
      } catch {
        // An incomplete pattern while typing matches nothing instead of throwing.
        checks.push(() => false);
      }
    }
    checks.push((f) => {
      const value = fieldValue(f, field).toLowerCase();
      switch (text.op) {
        case 'contains':
          return value.includes(needle);
        case 'notContains':
          return !value.includes(needle);
        case 'equals':
          return value === needle;
        case 'startsWith':
          return value.startsWith(needle);
        case 'endsWith':
          return value.endsWith(needle);
        case 'regex':
          return regex ? regex.test(fieldValue(f, field)) : false;
      }
    });
  }

  return (flow) => checks.every((check) => check(flow));
}

/** Mirrors crates/proxy-core/src/rules/matcher.rs so "Test your rule" agrees with the engine. */
export function matchesUrl(pattern: string, mode: 'wildcard' | 'regex' | 'exact', includeSubpaths: boolean, url: string): boolean {
  if (!pattern) return false;
  if (mode === 'regex') {
    try {
      return new RegExp(pattern).test(url);
    } catch {
      return false;
    }
  }
  if (mode === 'exact') {
    return url === pattern || (includeSubpaths && url.startsWith(pattern.endsWith('/') ? pattern : `${pattern}/`));
  }
  // A pattern without a scheme ("api.example.com/v1/*") applies to both http and https.
  const full = pattern.includes('://') ? pattern : `*://${pattern}`;
  const escaped = full.replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*').replace(/\?/g, '.');
  return new RegExp(`^${escaped}${includeSubpaths ? '(/.*)?' : ''}$`).test(url);
}
