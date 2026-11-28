import type { Backend } from './backend';
import { matchesUrl } from './filters';
import type {
  AndroidDevice,
  BodyData,
  CaInfo,
  ChangelogEntry,
  DeviceList,
  FlowDetail,
  FlowEvent,
  FlowSummary,
  Header,
  TraceLine,
  McpPrefs,
  McpStatus,
  RedirectRule,
  ProxyStatus,
  Rules,
  ScriptLogEntry,
  SearchScope,
  Settings,
  UpdatePrefs,
} from './types';

// Browser-only stand-in for the Rust engine: generates plausible traffic so the UI
// can be developed and checked without Tauri. Add ?seed=10000 to the URL to stress
// the table, ?quiet to stop live traffic.
//
// Updates: the mock has an update server configured and reports a newer version, whose
// download takes about a second. ?update=none answers "up to date", ?update=error makes
// the check fail, ?update=noarch offers no zip for this Mac, ?update=badzip makes the
// download fail.

interface Template {
  client: string;
  method: string;
  url: string;
  status: number;
  type: string | null;
  reqType?: string;
  /** Set for a sample that came in through an exposed port: the local URL the client used. */
  exposed?: string;
}

const TEMPLATES: Template[] = [
  { client: 'adb', method: 'GET', url: 'https://api.shop.example.com/v1/assets/total/', status: 200, type: 'application/json' },
  { client: 'adb', method: 'GET', url: 'https://api.shop.example.com/v2/plans/?action=direct_purchase', status: 200, type: 'application/json' },
  { client: 'adb', method: 'POST', url: 'https://api.shop.example.com/v1/user/logout/?logout_action=button_press', status: 200, type: 'application/json', reqType: 'application/json' },
  { client: 'adb', method: 'POST', url: 'https://api.shop.example.com/v1/user/update-push-token/?version_code=3.2.4', status: 200, type: 'application/json', reqType: 'application/x-www-form-urlencoded' },
  { client: 'adb', method: 'GET', url: 'https://api.shop.example.com/v1/address/reverse-geo-code/?latitude=35.7013&longitude=51.3371', status: 200, type: 'application/json' },
  { client: 'adb', method: 'GET', url: 'https://api.shop.example.com/v1/search/?page=1&discount%5Bmin%5D=1&has_ship_by_seller=1&sort=4', status: 200, type: 'application/json' },
  { client: 'adb', method: 'GET', url: 'https://api.shop.example.com/v1/application/info?clientBuildNumber=3204&platform=android', status: 200, type: 'application/json' },
  { client: 'adb', method: 'GET', url: 'https://static.shop.example.com/images/banner-1280.webp', status: 200, type: 'image/webp' },
  { client: 'adb', method: 'POST', url: 'https://tracker.example.net/collect', status: 204, type: null, reqType: 'application/json' },
  { client: 'adb', method: 'GET', url: 'http://connectivitycheck.example.org/generate_204', status: 204, type: null },
  { client: 'Safari', method: 'GET', url: 'https://www.example.com/', status: 200, type: 'text/html; charset=utf-8' },
  { client: 'Safari', method: 'GET', url: 'https://www.example.com/assets/app.3f9a.js', status: 200, type: 'application/javascript' },
  { client: 'Safari', method: 'GET', url: 'https://www.example.com/assets/app.11c0.css', status: 304, type: 'text/css' },
  { client: 'Safari', method: 'POST', url: 'https://www.example.com/graphql', status: 200, type: 'application/json', reqType: 'application/json' },
  { client: 'curl', method: 'GET', url: 'https://stage.example.com/v1/discovery/home', status: 200, type: 'application/json', exposed: 'http://localhost:4000/v1/discovery/home' },
  // A paired phone on an any-domain exposed port: named by its address.
  { client: '192.168.1.44', method: 'GET', url: 'https://api.shop.example.com/v1/cart/', status: 200, type: 'application/json', exposed: 'http://192.168.1.20:8888/https://api.shop.example.com/v1/cart/' },
  { client: 'curl', method: 'DELETE', url: 'https://api.shop.example.com/v1/cart/items/8812', status: 404, type: 'application/json' },
  { client: 'Simulator', method: 'PUT', url: 'https://api.shop.example.com/v1/profile/address/default/', status: 500, type: 'text/plain', reqType: 'application/json' },
  { client: 'Simulator', method: 'GET', url: 'https://feeds.example.org/rss.xml', status: 200, type: 'application/xml' },
  { client: 'Simulator', method: 'GET', url: 'https://www.example.com/old-path', status: 301, type: 'text/html' },
];

const RULES_KEY = 'proxyboy.mock.rules';
const SETTINGS_KEY = 'proxyboy.mock.settings';
const FILES_KEY = 'proxyboy.mock.files';
const UPDATE_KEY = 'proxyboy.mock.update';
const MCP_KEY = 'proxyboy.mock.mcp';

function load<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...(JSON.parse(raw) as T) } : fallback;
  } catch {
    return fallback;
  }
}

function save(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage can be unavailable (private window); the mock still works in memory.
  }
}

// A few rules to start from, written against the sample traffic above, so the preview
// has touched flows, live rules and something to open. They are replaced by whatever the
// preview saves.
const DEFAULT_RULES: Rules = {
  mocksEnabled: true,
  mocks: [
    {
      id: 'mock-app-info',
      name: 'Untitled',
      enabled: true,
      matcher: { url: 'https://api.shop.example.com/v1/application/info*', method: 'GET', mode: 'wildcard', includeSubpaths: false },
      delayMs: 0,
      target: { kind: 'file', path: '/mock/mocks/application-info.json', managed: true },
    },
  ],
  redirectsEnabled: true,
  redirects: [
    {
      id: 'mock-redirect-search',
      name: 'Untitled',
      enabled: true,
      matcher: { url: 'https://api.shop.example.com/v1/search/*', method: 'ANY', mode: 'wildcard', includeSubpaths: false },
      toScheme: 'http',
      toHost: 'localhost',
      toPort: 3000,
      toPath: '',
      toQuery: '',
      preserveHost: false,
    },
  ],
  exposedPortsEnabled: true,
  exposedPorts: [
    { id: 'mock-expose-4000', name: 'Untitled', enabled: true, localPort: 4000, remoteHost: 'stage.example.com', remotePort: 443, preserveHost: false, forceSsl: false, targetHeader: '', targets: [], anyDomain: false, pairedOnly: false },
    { id: 'mock-expose-8888', name: 'Untitled', enabled: true, localPort: 8888, remoteHost: '', remotePort: 443, preserveHost: false, forceSsl: false, targetHeader: '', targets: [], anyDomain: true, pairedOnly: true },
  ],
  scriptsEnabled: true,
  scripts: [
    {
      id: 'mock-script-cart',
      name: 'cart-flags',
      enabled: true,
      matcher: { url: 'https://api.shop.example.com/v1/cart/*', method: 'ANY', mode: 'wildcard', includeSubpaths: false },
      runOnRequest: false,
      runOnResponse: true,
      answerWithoutServer: false,
      code: 'async function onResponse(context, url, request, response) {\n  response.body.flags = { newCheckout: true };\n  return response;\n}\n',
    },
  ],
};

const DEFAULT_MCP_PREFS: McpPrefs = { enabled: false, port: 9191 };
const DEFAULT_UPDATE_PREFS: UpdatePrefs = { endpoint: 'https://proxyboy.example.com/api/latest', autoCheck: true };
// The mock's own idea of "this app" and "the latest release"; not tied to package.json.
const MOCK_VERSION = '1.1.0';
const MOCK_LATEST_VERSION = '1.2.0';
/** Two versions ahead of the mock app, so the dialog shows a change log with more than one entry. */
const MOCK_CHANGELOG: ChangelogEntry[] = [
  {
    version: '1.2.0',
    date: '2026-11-23',
    changes: [
      'Updates: the app tells you when a newer version is out and downloads it for you.',
      'Mock: a mock can now answer with a different file per HTTP method.',
      'Fixed: an exposed port with an IPv6 remote host could not be saved.',
    ],
  },
  { version: '1.1.1', date: '2026-11-23', changes: ['Fixed: the flow table kept its scroll position after Clear.'] },
];

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const DEFAULT_SETTINGS: Settings = {
  port: 9090,
  allowLan: true,
  sslExclude: [],
  ignoreUpstreamCertErrors: false,
  maxFlows: 10000,
  acceptTraceLines: true,
};

/** Trace lines a debugged app might send; the mock sprinkles them between its requests. */
const TRACE_LINE_TEMPLATES: Pick<TraceLine, 'level' | 'tag' | 'message' | 'data' | 'client'>[] = [
  { client: 'adb', level: 'info', tag: 'flags', message: 'new_checkout is on', data: { flag: 'new_checkout', enabled: true, source: 'remote config' } },
  { client: 'adb', level: 'debug', tag: 'cart', message: 'cart restored from disk', data: { items: 3, total: 1250000 } },
  { client: 'adb', level: 'warn', tag: 'checkout', message: 'address missing, falling back to the default one', data: null },
  { client: 'Safari', level: 'error', tag: 'payment', message: 'payment declined\n  at submitOrder (checkout.js:214)\n  at onClick (button.js:31)', data: { code: 'card_declined', retry: false } },
  { client: 'node', level: 'info', tag: null, message: 'feature flag sync finished in 182 ms', data: null },
  { client: 'adb', level: 'info', tag: 'flags', message: '{"flag":"plans_v2","enabled":false}', data: { flag: 'plans_v2', enabled: false } },
];

function sampleJson(id: number): string {
  const products = Array.from({ length: 6 + (id % 5) }, (_, i) => ({
    id: id * 100 + i,
    title: `Sample product ${i + 1}`,
    status: i % 3 === 0 ? 'out_of_stock' : 'marketable',
    order_limit: 5,
    rating: { rate: 80 + ((id + i) % 20), count: 12 * (i + 1) },
    properties: { is_ship_by_seller: i % 2 === 0, has_similar_variants: true },
    price: { selling_price: 125000 * (i + 1), discount_percent: (i * 7) % 40 },
    badges: ['fast_delivery', 'official'].slice(0, (i % 2) + 1),
  }));
  return JSON.stringify({ status: 200, data: { pager: { current_page: 1, total_pages: 12 }, products } });
}

function bodyOf(text: string | null, truncated = false): BodyData | null {
  if (text === null) return null;
  return { text, base64: null, size: new Blob([text]).size, truncated };
}

function responseText(t: Template, id: number): string | null {
  const type = t.type ?? '';
  if (!t.type || t.status === 204 || t.status === 304) return null;
  if (type.includes('json')) {
    return t.status >= 400 ? JSON.stringify({ status: t.status, error: 'Not found', trace_id: `mock-${id}` }) : sampleJson(id);
  }
  if (type.includes('html')) return '<!doctype html>\n<html>\n  <head><title>Example</title></head>\n  <body><h1>Hello</h1></body>\n</html>\n';
  if (type.includes('javascript')) return 'export function hello(name) {\n  return `Hello ${name}`;\n}\n';
  if (type.includes('css')) return 'body {\n  margin: 0;\n  font-family: system-ui;\n}\n';
  if (type.includes('xml')) return '<?xml version="1.0"?>\n<rss version="2.0"><channel><title>Feed</title><item><title>One</title></item></channel></rss>\n';
  if (type.includes('text')) return 'Internal Server Error';
  return null;
}

function requestText(t: Template): string | null {
  if (!t.reqType) return null;
  if (t.reqType.includes('json')) {
    return t.url.includes('graphql')
      ? JSON.stringify({ operationName: 'Home', query: 'query Home { viewer { id name } }', variables: {} })
      : JSON.stringify({ device_id: 'e399f5bccaa9bec7', push_enabled: true });
  }
  return 'token=abc123&platform=android&version=3204';
}

/** The path the pattern's closing `*` (or its "include subpaths" box) leaves open, as `path_base` in matcher.rs. */
function pathBase(matcher: RedirectRule['matcher']): string | null {
  const pattern = matcher.url.trim();
  const afterScheme = pattern.includes('://') ? pattern.slice(pattern.indexOf('://') + 3) : pattern;
  const slash = afterScheme.indexOf('/');
  const path = slash >= 0 ? afterScheme.slice(slash) : '';
  if (matcher.mode === 'regex') return null;
  if (matcher.mode === 'exact') return matcher.includeSubpaths && !path.includes('?') ? path : null;
  const open = path.endsWith('*');
  const base = open ? path.slice(0, -1) : path;
  return (open || matcher.includeSubpaths) && !/[*?]/.test(base) ? base : null;
}

/** As `join_rest` in redirect.rs: the rest of the path goes after the new path. */
function joinRest(next: string, base: string, rest: string): string {
  if (rest === '') return next;
  if (base.endsWith('/') || rest.startsWith('/')) return `${next.replace(/\/+$/, '')}/${rest.replace(/^\/+/, '')}`;
  return next + rest;
}

/**
 * Stands in for the engine's `preview_redirect` command and must follow `redirect::apply`
 * in crates/proxy-core: empty fields keep the original, a new host or scheme drops the old
 * explicit port, a rule for everything below a path moves that path and keeps the rest.
 * Throws when `url` is not an absolute http(s) or ws(s) URL.
 */
function previewRedirectUrl(rule: RedirectRule, url: string): string {
  let from: URL;
  try {
    from = new URL(url.trim());
  } catch {
    throw new Error(`Not an absolute http(s) or ws(s) URL: ${url}`);
  }
  const fromScheme = { 'http:': 'http', 'ws:': 'http', 'https:': 'https', 'wss:': 'https' }[from.protocol];
  if (!fromScheme || !from.hostname) throw new Error(`Not an absolute http(s) or ws(s) URL: ${url}`);
  const fromHost = from.hostname.replace(/^\[|\]$/g, '');
  // `URL` leaves a default port empty; the engine keeps one written out, which only matters
  // when the port is the same after the swap, and `authority` drops default ports anyway.
  const fromPort = from.port ? Number(from.port) : null;

  const scheme = rule.toScheme.trim().toLowerCase() || fromScheme;
  const host = rule.toHost.trim() || fromHost;
  const port = rule.toPort ?? (host !== fromHost || scheme !== fromScheme ? null : fromPort);

  let path = from.pathname;
  const toPath = rule.toPath.trim();
  if (toPath) {
    const next = toPath.startsWith('/') ? toPath : `/${toPath}`;
    const base = pathBase(rule.matcher);
    path = base !== null && path.startsWith(base) ? joinRest(next, base, path.slice(base.length)) : next;
  }
  const toQuery = rule.toQuery.trim().replace(/^\?+/, '');
  const query = toQuery || from.search.replace(/^\?/, '');

  const bracketed = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  const defaultPort = scheme === 'https' ? 443 : 80;
  const authority = port !== null && port !== defaultPort ? `${bracketed}:${port}` : bracketed;
  return `${scheme}://${authority}${path}${query ? `?${query}` : ''}`;
}

export function createMockBackend(): Backend {
  const params = new URLSearchParams(location.search);
  const seedCount = Number(params.get('seed') ?? 40);
  const quiet = params.has('quiet');
  /** How the pretend update server behaves: null (a newer version), none, error, noarch or badzip. */
  const updateMode = params.get('update');

  let nextId = 1;
  let capturing = true;
  let systemProxy = false;
  const flows = new Map<number, FlowSummary>();
  // Trace lines take their ids from the same counter as flows, as in the engine.
  const traceLines = new Map<number, TraceLine>();
  const templates = new Map<number, Template>();
  const listeners = new Set<(event: FlowEvent) => void>();
  let rules = load(RULES_KEY, DEFAULT_RULES);
  // Scripts do not run in the browser preview; saving one writes a line saying so,
  // which also gives the console view something to show.
  let scriptLogs: ScriptLogEntry[] = [];
  let scriptSeq = 0;
  let settings = load(SETTINGS_KEY, DEFAULT_SETTINGS);
  // The sample mock's file, so the preview has something to open in the editor.
  const files = load<Record<string, string>>(FILES_KEY, {
    '/mock/mocks/application-info.json': 'HTTP/1.1 200 OK\nContent-Type: application/json\nCache-Control: no-store\n\n{\n  "minimumBuild": 3100,\n  "forceUpdate": false,\n  "flags": {\n    "newCheckout": true\n  }\n}\n',
  });
  let updatePrefs = load(UPDATE_KEY, DEFAULT_UPDATE_PREFS);
  let mcpPrefs = load(MCP_KEY, DEFAULT_MCP_PREFS);
  // Nothing can scan a code shown by the mock, so one phone is paired from the start.
  const mockToken = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(36).padStart(2, '0')).join('').slice(0, 22);
  let paired: DeviceList = { token: mockToken(), devices: [{ ip: '192.168.1.44', name: 'Pixel 8', pairedAt: Date.now() - 42 * 60_000 }] };
  // As in the app: the proxy's own port cannot be shared, and the address follows the port.
  const mcpStatus = (): McpStatus => {
    const clash = mcpPrefs.enabled && mcpPrefs.port === settings.port;
    return {
      ...mcpPrefs,
      running: mcpPrefs.enabled && !clash,
      url: `http://127.0.0.1:${mcpPrefs.port}/mcp`,
      error: clash ? `Port ${mcpPrefs.port} is the proxy's own port. Choose another one.` : null,
    };
  };
  let updateDownloads = 0;
  let devices: AndroidDevice[] = [
    { serial: 'emulator-5554', model: 'sdk_gphone64_arm64', state: 'device', isEmulator: true, proxy: '' },
  ];

  const emit = (event: FlowEvent) => listeners.forEach((l) => l(event));

  function makeFlow(startedAt: number, completed: boolean): FlowSummary {
    const id = nextId++;
    const t = TEMPLATES[(id * 7) % TEMPLATES.length];
    templates.set(id, t);
    const url = new URL(t.url);
    const res = responseText(t, id);
    const req = requestText(t);
    // As the engine does: the exposed port first, then the first rule of each tool that matches.
    const tags: FlowSummary['tags'] = [];
    const ruleIds: string[] = [];
    const touch = (tag: FlowSummary['tags'][number], ruleId: string) => {
      tags.push(tag);
      ruleIds.push(ruleId);
    };
    const matching = <T extends { enabled: boolean; matcher: { url: string; method: string; mode: 'wildcard' | 'regex' | 'exact'; includeSubpaths: boolean } }>(enabled: boolean, list: T[]) =>
      enabled ? list.find((r) => r.enabled && (r.matcher.method === 'ANY' || r.matcher.method === t.method) && matchesUrl(r.matcher.url, r.matcher.mode, r.matcher.includeSubpaths, t.url)) : undefined;
    if (t.exposed) {
      const port = Number(new URL(t.exposed).port);
      touch('expose', rules.exposedPorts.find((r) => r.localPort === port)?.id ?? 'gone');
    }
    const script = matching(rules.scriptsEnabled, rules.scripts);
    if (script) touch('script', script.id);
    const mock = matching(rules.mocksEnabled, rules.mocks);
    const redirect = mock ? undefined : matching(rules.redirectsEnabled, rules.redirects);
    if (mock) touch('mock', mock.id);
    if (redirect) touch('redirect', redirect.id);
    const flow: FlowSummary = {
      id,
      method: t.method,
      url: t.url,
      scheme: url.protocol.replace(':', ''),
      host: url.host,
      path: url.pathname + url.search,
      client: t.client,
      clientAddr: `${/^\d/.test(t.client) ? t.client : '127.0.0.1'}:${50000 + (id % 9000)}`,
      status: completed ? t.status : null,
      state: completed ? 'completed' : 'pending',
      startedAt,
      durationMs: completed ? 30 + ((id * 37) % 400) : null,
      requestSize: req ? new Blob([req]).size : 0,
      responseSize: completed ? (res ? new Blob([res]).size : t.type?.startsWith('image') ? 48211 : 0) : null,
      requestContentType: t.reqType ?? null,
      responseContentType: completed ? t.type : null,
      httpVersion: url.protocol === 'https:' ? 'HTTP/2' : 'HTTP/1.1',
      source: t.exposed ? 'exposed' : 'proxy',
      tags,
      ruleIds,
      isWebsocket: false,
      error: null,
    };
    flows.set(id, flow);
    return flow;
  }

  function makeTraceLine(time: number): TraceLine {
    const id = nextId++;
    const line: TraceLine = { ...TRACE_LINE_TEMPLATES[id % TRACE_LINE_TEMPLATES.length], id, time, clientAddr: `127.0.0.1:${50000 + (id % 9000)}` };
    traceLines.set(id, line);
    return line;
  }

  const now = Date.now();
  for (let i = 0; i < seedCount; i++) {
    if (i % 6 === 2) makeTraceLine(now - (seedCount - i) * 900 - 300);
    makeFlow(now - (seedCount - i) * 900, true);
  }

  if (!quiet) {
    let tick = 0;
    setInterval(() => {
      if (!capturing) return;
      // Every third time a trace line comes just before the request, as from code that logs and then calls.
      if (settings.acceptTraceLines && tick++ % 3 === 0) emit({ type: 'traceLines', lines: [makeTraceLine(Date.now())] });
      const pending = makeFlow(Date.now(), false);
      emit({ type: 'upsert', flows: [pending] });
      setTimeout(() => {
        const current = flows.get(pending.id);
        if (!current) return;
        const t = templates.get(pending.id)!;
        const res = responseText(t, pending.id);
        const done: FlowSummary = {
          ...current,
          status: t.status,
          state: 'completed',
          durationMs: Date.now() - current.startedAt,
          responseSize: res ? new Blob([res]).size : 0,
          responseContentType: t.type,
        };
        flows.set(done.id, done);
        emit({ type: 'upsert', flows: [done] });
      }, 150 + Math.random() * 600);
    }, 1400);
  }

  const status = (): ProxyStatus => ({
    running: true,
    capturing,
    port: settings.port,
    // Wi-Fi with a VPN up: the VPN carries the traffic, but a phone reaches the Wi-Fi address.
    addresses: settings.allowLan ? ['192.168.1.20', '10.8.0.6', '127.0.0.1'] : ['127.0.0.1'],
    networks: settings.allowLan
      ? [
          { ip: '192.168.1.20', interface: 'en0', label: 'Wi-Fi', kind: 'wifi' },
          { ip: '10.8.0.6', interface: 'utun4', label: 'VPN', kind: 'vpn' },
        ]
      : [],
    error: null,
    systemProxyEnabled: systemProxy,
    exposedListeners: rules.exposedPortsEnabled
      ? rules.exposedPorts
          .filter((r) => r.enabled)
          // The mock cannot resolve names; a host without a dot stands in for a typo.
          .map((r) => ({ ruleId: r.id, localPort: r.localPort, error: null, warning: r.anyDomain || r.remoteHost.includes('.') ? null : `Host not found: ${r.remoteHost}` }))
      : [],
  });

  let ca: CaInfo = {
    certPath: '~/Library/Application Support/com.proxyboy.desktop/ca/proxyboy-ca.pem',
    commonName: 'Proxyboy CA',
    fingerprint: '4A:1F:9C:22:7B:E0:53:D8:0C:61:AA:34:19:F7:2E:85:6D:90:BB:01:C3:58:7A:E4:2F:16:9D:40:B7:63:E8:15',
    notAfter: '2036-11-22',
    trustedOnMac: false,
  };

  /** Where a redirect that touched the flow sends it, as the engine reports it. */
  function redirectedUrl(flow: FlowSummary): string | null {
    const rule = rules.redirects.find((r) => r.id === flow.ruleIds[flow.tags.indexOf('redirect')]);
    if (!rule) return null;
    return previewRedirectUrl(rule, flow.url);
  }

  function detailOf(id: number): FlowDetail | null {
    const flow = flows.get(id);
    const t = templates.get(id);
    if (!flow || !t) return null;
    const requestHeaders: Header[] = [
      { name: 'host', value: flow.host },
      { name: 'client', value: 'android' },
      { name: 'applicationversion', value: '3204' },
      { name: 'accept', value: 'application/json' },
      { name: 'accept-encoding', value: 'gzip' },
      { name: 'authorization', value: 'Bearer mock.token.value' },
      { name: 'cookie', value: 'session=abc123; theme=dark; ab_bucket=7' },
      { name: 'user-agent', value: 'Mozilla/5.0 (Linux; Android 15; sdk_gphone64_arm64) AppleWebKit/537.36 Mobile Safari/537.36' },
    ];
    if (t.reqType) requestHeaders.push({ name: 'content-type', value: t.reqType });
    const responseHeaders: Header[] =
      flow.state === 'completed'
        ? [
            ...(t.type ? [{ name: 'content-type', value: t.type }] : []),
            { name: 'date', value: new Date(flow.startedAt).toUTCString() },
            { name: 'server', value: 'mock' },
            { name: 'cache-control', value: 'no-store' },
            { name: 'set-cookie', value: 'session=abc123; Path=/; HttpOnly' },
            { name: 'x-request-id', value: `mock-${id}` },
          ]
        : [];
    return {
      ...flow,
      requestHeaders,
      responseHeaders,
      requestBody: bodyOf(requestText(t)),
      responseBody:
        flow.state === 'completed'
          ? t.type?.startsWith('image')
            ? { text: null, base64: 'UklGRiQAAABXRUJQVlA4IBgAAAAwAQCdASoBAAEAAwA0JaQAA3AA/vuUAAA=', size: 48211, truncated: false }
            : bodyOf(responseText(t, id))
          : null,
      statusText: flow.status === 200 ? 'OK' : flow.status === 404 ? 'Not Found' : null,
      upstreamUrl: redirectedUrl(flow),
      requestedUrl: t.exposed ?? null,
    };
  }

  return {
    isMock: true,

    log(level, message) {
      (level === 'error' ? console.error : console.info)(`[ui:${level}] ${message}`);
    },

    setWindowTheme: async () => undefined,

    getStatus: async () => status(),

    async subscribeFlows(onEvent) {
      listeners.add(onEvent);
      onEvent({ type: 'upsert', flows: [...flows.values()] });
      onEvent({ type: 'traceLines', lines: [...traceLines.values()] });
      return () => listeners.delete(onEvent);
    },

    getFlow: async (id) => detailOf(id),

    async searchFlows(query, scope) {
      const needle = query.trim().toLowerCase();
      if (!needle) return [];
      const has = (text: string | null | undefined) => (text ?? '').toLowerCase().includes(needle);
      const inHeaders = (headers: Header[]) => headers.some((h) => has(`${h.name}: ${h.value}`));
      const ids: number[] = [];
      for (const id of flows.keys()) {
        const d = detailOf(id);
        if (!d) continue;
        const hit: Record<SearchScope, () => boolean> = {
          requestHeader: () => inHeaders(d.requestHeaders),
          responseHeader: () => inHeaders(d.responseHeaders),
          requestBody: () => has(d.requestBody?.text),
          responseBody: () => has(d.responseBody?.text),
          any: () => has(d.url) || inHeaders(d.requestHeaders) || inHeaders(d.responseHeaders) || has(d.requestBody?.text) || has(d.responseBody?.text),
        };
        if (hit[scope]()) ids.push(id);
      }
      return ids;
    },

    async clearFlows(ids) {
      if (!ids) {
        flows.clear();
        traceLines.clear();
        templates.clear();
        emit({ type: 'cleared' });
        return;
      }
      ids.forEach((id) => {
        flows.delete(id);
        traceLines.delete(id);
        templates.delete(id);
      });
      emit({ type: 'removed', ids });
    },

    async setCapturing(value) {
      capturing = value;
    },

    getRules: async () => structuredClone(rules),
    async saveRules(next) {
      for (const script of next.scripts ?? []) {
        const before = rules.scripts?.find((r) => r.id === script.id);
        if (before?.code !== script.code || before?.enabled !== script.enabled) {
          scriptLogs.push({
            seq: ++scriptSeq,
            time: Date.now(),
            level: 'info',
            ruleId: script.id,
            ruleName: script.name,
            phase: 'request',
            url: script.matcher.url,
            message: 'Saved. Scripts only run in the desktop app, not in this browser preview.',
          });
        }
      }
      rules = structuredClone(next);
      save(RULES_KEY, rules);
      return status();
    },

    previewRedirect: async (rule, url) => previewRedirectUrl(rule, url),
    async readTextFile(path) {
      if (path in files) return files[path];
      throw new Error(`File not found: ${path}`);
    },
    async writeMockFile(ruleId, content, extension) {
      const path = `~/Library/Application Support/com.proxyboy.desktop/mocks/${ruleId}.${extension}`;
      files[path] = content;
      save(FILES_KEY, files);
      return path;
    },
    pickFile: async () => window.prompt('Path of the local file (mock backend)', '/Users/me/mocks/response.json'),
    pickDirectory: async () => window.prompt('Path of the local directory (mock backend)', '/Users/me/mocks'),

    getScriptLogs: async (after) => scriptLogs.filter((entry) => entry.seq > after),
    async clearScriptLogs() {
      scriptLogs = [];
    },

    getSettings: async () => structuredClone(settings),
    async saveSettings(next) {
      settings = structuredClone(next);
      save(SETTINGS_KEY, settings);
      return status();
    },

    getCaInfo: async () => ca,
    async installCaOnMac() {
      ca = { ...ca, trustedOnMac: true };
      return ca;
    },
    revealCa: async () => undefined,
    async setSystemProxy(enabled) {
      systemProxy = enabled;
      return status();
    },

    listAndroidDevices: async () => devices,
    async setAndroidProxy(serial, enabled) {
      devices = devices.map((d) => (d.serial === serial ? { ...d, proxy: enabled ? `localhost:${settings.port}` : '' } : d));
      return devices;
    },
    installCaOnAndroid: async () => '/sdcard/Download/proxyboy-ca.crt',

    listIosSimulators: async () => [{ udid: 'A1B2C3D4-0000-1111-2222-333344445555', name: 'iPhone 17 Pro', runtime: 'iOS 27.0' }],
    installCaOnIosSimulator: async () => undefined,

    getAppVersion: async () => MOCK_VERSION,
    getUpdatePrefs: async () => ({ ...updatePrefs }),
    async saveUpdatePrefs(next) {
      const endpoint = next.endpoint.trim();
      if (endpoint && !/^https?:\/\/[^/]/i.test(endpoint)) throw new Error(`The update server address must start with http:// or https://: ${endpoint}`);
      // As in the app: an empty address goes back to the built-in one.
      updatePrefs = { endpoint: endpoint || DEFAULT_UPDATE_PREFS.endpoint, autoCheck: next.autoCheck };
      save(UPDATE_KEY, updatePrefs);
      return { ...updatePrefs };
    },
    async checkForUpdate(endpoint) {
      await sleep(500);
      if (!endpoint.trim()) throw new Error('No update server is configured');
      let host: string;
      try {
        host = new URL(endpoint).host;
      } catch {
        throw new Error(`The update server address is not a valid URL: ${endpoint}`);
      }
      if (updateMode === 'error') throw new Error(`Could not connect to ${host}: Connection refused (os error 61)`);
      const upToDate = updateMode === 'none';
      const version = upToDate ? MOCK_VERSION : MOCK_LATEST_VERSION;
      const fileName = `Proxyboy-${version}-arm64.zip`;
      return {
        currentVersion: MOCK_VERSION,
        latestVersion: version,
        updateAvailable: !upToDate,
        publishedAt: '2026-11-23',
        changelog: upToDate ? [] : MOCK_CHANGELOG,
        arch: 'arm64',
        download:
          updateMode === 'noarch'
            ? null
            : { url: `https://files.example.com/proxyboy/${fileName}`, fileName, size: 8327434, sha256: '9f2c7a1e5b3d48c6a0e4f7b2d1c3958e6a7b0c4d2e1f3a5b7c9d0e2f4a6b8c1d' },
      };
    },
    async downloadUpdate(download) {
      await sleep(1200);
      if (updateMode === 'badzip') {
        throw new Error(`The downloaded file does not match the checksum ${new URL(download.url).host} announced, so it was not kept. It may be damaged or may have been changed on the way.`);
      }
      // Like the app: a second download does not replace the first.
      const copy = updateDownloads++;
      return `/Users/me/Downloads/${copy === 0 ? download.fileName : download.fileName.replace(/\.zip$/, ` (${copy}).zip`)}`;
    },
    revealDownloadedUpdate: async () => undefined,

    getDevices: async () => structuredClone(paired),
    async removeDevice(ip) {
      paired = { ...paired, devices: paired.devices.filter((device) => device.ip !== ip) };
      return structuredClone(paired);
    },
    async resetPairingToken() {
      paired = { ...paired, token: mockToken() };
      return structuredClone(paired);
    },

    getMcpStatus: async () => mcpStatus(),
    async saveMcpPrefs(next) {
      if (!next.port) throw new Error('The MCP port must be between 1 and 65535');
      mcpPrefs = { enabled: next.enabled, port: next.port };
      save(MCP_KEY, mcpPrefs);
      return mcpStatus();
    },
    // Nothing but the page changes the mock's state.
    onExternalChange: async () => () => undefined,
    // A browser has no menu bar.
    setMenuState: async () => undefined,
    onMenu: async () => () => undefined,
  };
}
