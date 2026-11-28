import { newId } from '../lib/format';
import type { MockRule, RedirectRule, Matcher, ExposedPort, ScriptRule } from '../lib/types';

export function emptyMatcher(): Matcher {
  return { url: '', method: 'ANY', mode: 'wildcard', includeSubpaths: false };
}

export function newMockRule(): MockRule {
  return { id: newId(), name: 'Untitled', enabled: true, matcher: emptyMatcher(), delayMs: 0, target: { kind: 'file', path: '', managed: true } };
}

export function newRedirectRule(): RedirectRule {
  return { id: newId(), name: 'Untitled', enabled: true, matcher: emptyMatcher(), toScheme: '', toHost: '', toPort: null, toPath: '', toQuery: '', preserveHost: false };
}

export function newExposedPort(): ExposedPort {
  return { id: newId(), name: 'Untitled', enabled: true, localPort: 4000, remoteHost: '', remotePort: 443, preserveHost: false, forceSsl: false, targetHeader: '', targets: [], anyDomain: false, pairedOnly: false };
}

/** File extension for an editor-managed mock file; a plain body gets its content type from it. */
export function extensionFor(content: string): string {
  const head = content.trimStart();
  if (head.startsWith('HTTP/')) return 'http';
  if (head.startsWith('{') || head.startsWith('[')) return 'json';
  if (head.startsWith('<')) return head.toLowerCase().startsWith('<!doctype html') || head.toLowerCase().startsWith('<html') ? 'html' : 'xml';
  return 'txt';
}

/**
 * Takes apart a URL typed or pasted where a redirect's host goes, such as
 * `https://stage.example.com:8443/api/?debug=1`: the host stays in the field, and the
 * protocol, port, path and query go to their own fields where those are still empty.
 * A plain host name is left as it is.
 */
export function splitHostUrl(rule: RedirectRule): RedirectRule {
  const text = rule.toHost.trim();
  // A bare host has none of these; an IPv6 address in brackets has only colons inside them.
  if (!/[/?#]|:\d+$/.test(text)) return rule;
  const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(text)?.[1].toLowerCase();
  let url: URL;
  try {
    url = new URL(scheme ? text : `http://${text}`);
  } catch {
    return rule;
  }
  if (!url.hostname) return rule;
  const protocol = scheme === 'https' || scheme === 'wss' ? 'https' : scheme === 'http' || scheme === 'ws' ? 'http' : '';
  // "https://host/" names a server, not the path "/".
  const path = url.pathname === '/' ? '' : url.pathname;
  return {
    ...rule,
    toHost: url.hostname,
    toScheme: rule.toScheme || protocol,
    toPort: rule.toPort ?? (url.port ? Number(url.port) : null),
    toPath: rule.toPath.trim() ? rule.toPath : path,
    toQuery: rule.toQuery.trim() ? rule.toQuery : url.search.replace(/^\?/, ''),
  };
}

/** Starting point for a new script: both functions, with the common edits as comments. */
export const SCRIPT_TEMPLATE = `// Runs before the request is sent to the server (when "Request" is ticked).
// Change request.method, scheme, host, port, path, queries, headers or body, then return it.
async function onRequest(context, url, request) {
  // console.log(request);
  console.log(url);

  // Add or change a header (names are case-insensitive)
  // request.headers["X-Debug"] = "1";

  // Add or change a query parameter
  // request.queries["page"] = "2";

  // Edit the body. JSON and form bodies arrive as objects, other text as a string.
  // request.body.name = "changed";

  return request;
}

// Runs before the response goes back to the client (when "Response" is ticked).
// Change response.statusCode, headers or body, then return it.
async function onResponse(context, url, request, response) {
  // console.log(response.statusCode, response.body);

  // response.statusCode = 500;
  // response.headers["Content-Type"] = "application/json";
  // response.body.items = [];

  // Or answer with the contents of a file
  // response.bodyFilePath = "~/Desktop/mock.json";

  return response;
}
`;

export function newScriptRule(): ScriptRule {
  return { id: newId(), name: 'Untitled', enabled: true, matcher: emptyMatcher(), runOnRequest: true, runOnResponse: true, answerWithoutServer: false, code: SCRIPT_TEMPLATE };
}
