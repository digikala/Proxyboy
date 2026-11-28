// Data contract shared with the Rust side (serde, camelCase).
// Keep in sync with crates/proxy-core/src/flow.rs, src/app_log.rs and src/rules/mod.rs
// (and src-tauri/src/update.rs for the update types at the end).

export type FlowState = 'pending' | 'completed' | 'failed';
export type FlowSource = 'proxy' | 'exposed';
/** Which tool touched the flow. */
export type FlowTag = 'mock' | 'redirect' | 'script' | 'expose';

export interface FlowSummary {
  id: number;
  method: string;
  /** Full URL as the client requested it. */
  url: string;
  scheme: string;
  host: string;
  /** Path including the query string. */
  path: string;
  /** Display name of the client: app name, "adb", or the remote IP. */
  client: string;
  clientAddr: string;
  status: number | null;
  state: FlowState;
  /** Epoch milliseconds. */
  startedAt: number;
  durationMs: number | null;
  requestSize: number;
  responseSize: number | null;
  requestContentType: string | null;
  responseContentType: string | null;
  httpVersion: string;
  source: FlowSource;
  tags: FlowTag[];
  /** The rule behind each entry of `tags`, in the same order. */
  ruleIds: string[];
  isWebsocket: boolean;
  error: string | null;
}

export interface Header {
  name: string;
  value: string;
}

export interface BodyData {
  /** Decoded (content-encoding removed) body when it is valid UTF-8. */
  text: string | null;
  /** Decoded body as base64 when it is binary. */
  base64: string | null;
  /** Size on the wire in bytes. */
  size: number;
  /** True when the body exceeded the capture cap and was cut. */
  truncated: boolean;
}

export interface FlowDetail extends FlowSummary {
  requestHeaders: Header[];
  responseHeaders: Header[];
  requestBody: BodyData | null;
  responseBody: BodyData | null;
  statusText: string | null;
  /** Where the request was really sent, when a redirect changed its destination. */
  upstreamUrl: string | null;
  /**
   * The URL the client typed, when it differs from `url`: a request that came in through an exposed port is
   * listed under its remote URL, not http://localhost:<port>/...
   */
  requestedUrl: string | null;
}

/** Part of a flow a full-text search looks at ("any" = URL, headers and bodies). */
export type SearchScope = 'any' | 'requestHeader' | 'responseHeader' | 'requestBody' | 'responseBody';

export type TraceLevel = 'debug' | 'info' | 'warn' | 'error';

/** One trace line sent by an app to the proxy's /trace page. */
export interface TraceLine {
  /** From the same sequence as flow ids, so both sort into arrival order together. */
  id: number;
  /** When the line reached the proxy, in epoch milliseconds. */
  time: number;
  level: TraceLevel;
  /** A short label the sender chose to group its lines. */
  tag: string | null;
  message: string;
  /** Structured values sent along with the message. */
  data: unknown;
  client: string;
  clientAddr: string;
}

export type FlowEvent =
  | { type: 'upsert'; flows: FlowSummary[] }
  /** New trace lines, or changed ones (a line is renamed once its sender is known). */
  | { type: 'traceLines'; lines: TraceLine[] }
  /** Flows and trace lines share one id sequence, so this covers both. */
  | { type: 'removed'; ids: number[] }
  | { type: 'cleared' };

// ---------------------------------------------------------------- rules

export type MatchMode = 'wildcard' | 'regex' | 'exact';

export interface Matcher {
  url: string;
  /** "ANY" or an HTTP method. */
  method: string;
  mode: MatchMode;
  includeSubpaths: boolean;
}

export type MockTarget =
  /** managed: the file lives in the app's mocks folder and is edited in the built-in editor. */
  | { kind: 'file'; path: string; managed: boolean }
  | { kind: 'directory'; path: string };

export interface MockRule {
  id: string;
  name: string;
  enabled: boolean;
  matcher: Matcher;
  delayMs: number;
  target: MockTarget;
}

export interface RedirectRule {
  id: string;
  name: string;
  enabled: boolean;
  matcher: Matcher;
  /** Empty / null fields keep the original value. */
  toScheme: string;
  toHost: string;
  toPort: number | null;
  toPath: string;
  toQuery: string;
  preserveHost: boolean;
}

/** One more remote server reachable through an exposed port's local port. */
export interface ExposedTarget {
  /** Value of the selector header that picks this target; the host is used when empty. */
  name: string;
  host: string;
  port: number;
}

export interface ExposedPort {
  id: string;
  name: string;
  enabled: boolean;
  localPort: number;
  /** The default remote server, used when a request does not select another one. */
  remoteHost: string;
  remotePort: number;
  preserveHost: boolean;
  forceSsl: boolean;
  /** Request header that selects one of `targets`. Empty means X-Proxyboy-Target. */
  targetHeader: string;
  targets: ExposedTarget[];
  /**
   * Serve any server: the request names it at the start of its path, as in
   * `/https://api.example.com/v1/users`. `remoteHost` and `targets` are then unused.
   */
  anyDomain: boolean;
  /** Only this Mac and devices paired through the QR code may use the port. */
  pairedOnly: boolean;
}

/** A device paired to use the exposed ports that are limited to paired devices. */
export interface PairedDevice {
  ip: string;
  /** What the device called itself when it paired. May be empty. */
  name: string;
  /** Epoch milliseconds. */
  pairedAt: number;
}

export interface DeviceList {
  /** The secret a device shows to pair. It goes into the QR code. */
  token: string;
  devices: PairedDevice[];
}

export const DEFAULT_TARGET_HEADER = 'X-Proxyboy-Target';

/** A JavaScript snippet that can change matching requests and responses. */
export interface ScriptRule {
  id: string;
  name: string;
  enabled: boolean;
  matcher: Matcher;
  /** Call onRequest before the request is sent. */
  runOnRequest: boolean;
  /** Call onResponse before the response goes back to the client. */
  runOnResponse: boolean;
  /** Do not contact the server; onResponse builds the whole response. */
  answerWithoutServer: boolean;
  code: string;
}

/** One line in the script console. */
export interface ScriptLogEntry {
  /** Increases by one per entry; used to ask for "everything after N". */
  seq: number;
  /** Epoch milliseconds. */
  time: number;
  level: 'log' | 'info' | 'warn' | 'error';
  ruleId: string;
  ruleName: string;
  phase: 'request' | 'response';
  url: string;
  message: string;
}

export interface Rules {
  mocksEnabled: boolean;
  mocks: MockRule[];
  redirectsEnabled: boolean;
  redirects: RedirectRule[];
  exposedPortsEnabled: boolean;
  exposedPorts: ExposedPort[];
  scriptsEnabled: boolean;
  scripts: ScriptRule[];
}

// ---------------------------------------------------------------- settings / status

export interface Settings {
  port: number;
  /** Listen on all interfaces so phones and emulators can connect. */
  allowLan: boolean;
  /** Hosts (wildcards allowed) that are tunnelled without decrypting. */
  sslExclude: string[];
  ignoreUpstreamCertErrors: boolean;
  maxFlows: number;
  /** Take trace lines that apps send to the proxy's /trace page. */
  acceptTraceLines: boolean;
}

export interface ExposedListenerStatus {
  ruleId: string;
  localPort: number;
  /** Why the port is not being served. */
  error: string | null;
  /** The port is served but requests will fail, e.g. the remote host does not resolve. */
  warning: string | null;
}

/** What kind of network an address is on. A VPN address is reachable only from the same VPN. */
export type NetworkKind = 'wifi' | 'ethernet' | 'bridge' | 'vpn' | 'other';

/** One address of this Mac on one network. */
export interface Network {
  ip: string;
  /** The interface's own name, such as `en0` or `utun6`. */
  interface: string;
  /** What macOS calls the interface, such as "Wi-Fi" or "Thunderbolt Bridge". */
  label: string;
  kind: NetworkKind;
}

export interface ProxyStatus {
  running: boolean;
  capturing: boolean;
  port: number;
  /** Addresses a device can use to reach the proxy, best first: those of `networks`, then 127.0.0.1. */
  addresses: string[];
  /** The networks other devices can reach this Mac on, best first. Empty while they may not connect. */
  networks: Network[];
  error: string | null;
  systemProxyEnabled: boolean;
  exposedListeners: ExposedListenerStatus[];
}

export interface CaInfo {
  /** Path of the root certificate (PEM). */
  certPath: string;
  /** The certificate's own name, as keychains and devices list it. */
  commonName: string;
  /** SHA-256 fingerprint, colon separated. */
  fingerprint: string;
  notAfter: string;
  /** Whether macOS currently trusts the certificate. */
  trustedOnMac: boolean;
}

export interface AndroidDevice {
  serial: string;
  model: string;
  state: string;
  isEmulator: boolean;
  /** Current global http_proxy value on the device, empty when none. */
  proxy: string;
}

export interface IosSimulator {
  udid: string;
  name: string;
  runtime: string;
}

// ---------------------------------------------------------------- AI agents (MCP)

/** Settings → AI agents. Saved by the app shell, apart from the proxy's settings. */
export interface McpPrefs {
  /** Whether agents on this Mac may connect. Off until the user opts in. */
  enabled: boolean;
  port: number;
}

/** The saved preferences and what came of them. */
export interface McpStatus extends McpPrefs {
  running: boolean;
  /** The address an agent connects to. */
  url: string;
  /** Why the endpoint is enabled but not running. */
  error: string | null;
}

/** Something that changed without the window asking for it: an agent did it, or a device paired. */
export type ExternalChange =
  | { type: 'rules'; rules: Rules; status: ProxyStatus }
  | { type: 'capturing'; capturing: boolean }
  | { type: 'devices'; list: DeviceList };

// ---------------------------------------------------------------- updates

/** Settings → Updates. Saved by the app shell, apart from the proxy's settings. */
export interface UpdatePrefs {
  /** URL that answers with the latest release. Empty: updates are not configured. */
  endpoint: string;
  /** Check shortly after launch and every few hours. */
  autoCheck: boolean;
}

export interface UpdateDownload {
  url: string;
  fileName: string;
  /** Size in bytes, when the server said. */
  size: number | null;
  sha256: string | null;
}

/** One version in the change log. */
export interface ChangelogEntry {
  version: string;
  /** Release date, YYYY-MM-DD. */
  date: string | null;
  /** One line per change, as plain text. */
  changes: string[];
}

/** Answer of the update endpoint, compared with the running app. */
export interface UpdateCheck {
  currentVersion: string;
  /** Null when the server has not published a release yet. */
  latestVersion: string | null;
  updateAvailable: boolean;
  /** Release date of the latest version: YYYY-MM-DD, or a full ISO 8601 time. */
  publishedAt: string | null;
  /** What changed in each version newer than the running one, newest first; may be empty. */
  changelog: ChangelogEntry[];
  /** This Mac's architecture as releases name it: arm64 or x64. */
  arch: string;
  /** The zip for this Mac, or null when the release has none for its architecture. */
  download: UpdateDownload | null;
}
