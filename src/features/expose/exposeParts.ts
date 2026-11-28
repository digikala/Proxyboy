import { DEFAULT_TARGET_HEADER, type ExposedListenerStatus, type ExposedPort, type ExposedTarget } from '../../lib/types';

/** The header that picks one of a port's domains when the rule names none: `X-Proxyboy-Target`. */
export const DEFAULT_SELECTOR_HEADER = DEFAULT_TARGET_HEADER;

/**
 * Where an app on the other side of an exposed port sends its trace lines. The engine
 * serves `/proxyboy.gate/trace`.
 */
export const TRACE_PATH = '/proxyboy.gate/trace';

/** The port offered for a first paired-only port, or the next one nothing else uses. */
export const FIRST_PORT = 8888;

/** What a port reaches: the three ways of the "Reaches" control. */
export type Reach = 'one' | 'several' | 'any';

/** The mode a saved rule is in: any host, a header picking among several, or one host. */
export function reachOf(rule: ExposedPort): Reach {
  if (rule.anyDomain) return 'any';
  return (rule.targets ?? []).length > 0 ? 'several' : 'one';
}

/**
 * Accepts a host name or a pasted URL. A port written in the text ("host:8080") wins
 * over the port field, so pasting an address does not silently keep the old port.
 */
export function parseHost(value: string, port: number): { host: string; port: number } {
  const authority = value
    .trim()
    .replace(/^https?:\/\//, '')
    .replace(/\/.*$/, '');
  const withPort = /^(.*):(\d{1,5})$/.exec(authority);
  return withPort ? { host: withPort[1], port: Math.min(65535, Number(withPort[2])) } : { host: authority, port };
}

/** A port typed in a field: digits only, never past the last port there is. */
export function portOf(text: string): number {
  return Math.min(65535, Number(text.replace(/\D/g, '')) || 0);
}

/**
 * The rule as it is saved: hosts taken out of pasted URLs, empty domain rows dropped,
 * the header name trimmed. Every request on an any-host port names its own server, so
 * the settings that only make sense for a fixed server are switched off with it.
 */
export function normalizeExpose(rule: ExposedPort): ExposedPort {
  if (rule.anyDomain) return { ...rule, preserveHost: false, forceSsl: false };
  const { host: remoteHost, port: remotePort } = parseHost(rule.remoteHost, rule.remotePort);
  const targets: ExposedTarget[] = (rule.targets ?? []).map((t) => ({ name: t.name.trim(), ...parseHost(t.host, t.port) })).filter((t) => t.name || t.host);
  return { ...rule, remoteHost, remotePort, targetHeader: (rule.targetHeader ?? '').trim(), targets };
}

/** Why the draft cannot be saved, in a sentence for a toast; null when it can. The old exposed port dialog's checks, in its order. */
export function exposeProblem(draft: ExposedPort, others: ExposedPort[], proxyPort: number | undefined): string | null {
  if (draft.localPort < 1) return 'Ports must be between 1 and 65535';
  if (draft.localPort === proxyPort) return `Port ${draft.localPort} is used by the proxy itself`;
  if (others.some((o) => o.id !== draft.id && o.enabled && o.localPort === draft.localPort)) return `Another exposed port already listens on ${draft.localPort}`;
  if (draft.anyDomain) return null;

  const rule = normalizeExpose(draft);
  if (!rule.remoteHost) return 'Enter the remote host';
  if (rule.remotePort < 1) return 'Ports must be between 1 and 65535';
  if (!/^[A-Za-z0-9!#$%&'*+.^_`|~-]*$/.test(rule.targetHeader)) return 'The header name may only contain letters, digits and dashes';
  if (rule.targets.some((t) => !t.host)) return 'Every extra domain needs a host';
  if (rule.targets.some((t) => t.port < 1)) return 'Ports must be between 1 and 65535';
  const selectors = [rule.remoteHost, ...rule.targets.map((t) => t.name || t.host)].map((v) => v.toLowerCase());
  const duplicate = selectors.find((v, i) => selectors.indexOf(v) !== i);
  if (duplicate) return `"${duplicate}" is used twice; each header value must pick one domain`;
  return null;
}

/** `legacy.shop.test`, with the port only when it is not the scheme's usual one. */
function hostLine(host: string, port: number): string {
  if (!host.trim()) return 'a host';
  return port === 443 || port === 80 ? host.trim() : `${host.trim()}:${port}`;
}

/** What the port reaches, in a few words: `any host`, `api.shop.test + 2 by header`, `legacy.shop.test`. */
export function reachLine(rule: ExposedPort): string {
  if (rule.anyDomain) return 'any host';
  // Rows still being filled in do not count yet.
  const extra = (rule.targets ?? []).filter((t) => t.name.trim() || t.host.trim()).length;
  const host = hostLine(rule.remoteHost, rule.remotePort);
  return extra > 0 ? `${host} + ${extra} by header` : host;
}

/** The second line of a port in the list: what it reaches and who may use it. */
export function rowLine(rule: ExposedPort): string {
  return rule.pairedOnly ? `${reachLine(rule)} · paired only` : reachLine(rule);
}

/** Every address a port answers on, this Mac first. */
export function listenAddresses(addresses: string[] | undefined, port: number): string[] {
  const lan = (addresses ?? []).filter((a) => a !== '127.0.0.1').map((a) => `${a}:${port}`);
  return [`localhost:${port}`, ...lan];
}

/** The hint under the local port: where it listens. */
export function listenHint(addresses: string[] | undefined, port: number): string {
  const [local, ...lan] = listenAddresses(addresses, port || 0);
  return lan.length ? `Reachable on this Mac at ${local} and from other devices at ${lan.join(', ')}.` : `Reachable on this Mac only, at ${local}. Allow phones and other devices in Settings.`;
}

/** What a port's listener says, for the list and the chip beside the title. */
export type PortState = { kind: 'off' } | { kind: 'starting' } | { kind: 'open' } | { kind: 'warn'; reason: string } | { kind: 'err'; reason: string };

export function portState(rule: ExposedPort, toolEnabled: boolean, listeners: ExposedListenerStatus[] | undefined): PortState {
  if (!toolEnabled || !rule.enabled) return { kind: 'off' };
  const listener = listeners?.find((l) => l.ruleId === rule.id);
  if (!listener) return { kind: 'starting' };
  if (listener.error) return { kind: 'err', reason: listener.error };
  if (listener.warning) return { kind: 'warn', reason: listener.warning };
  return { kind: 'open' };
}

/** The first port no exposed port and not the proxy uses, from `from` up. */
export function freePort(rules: ExposedPort[], proxyPort: number | undefined, from = FIRST_PORT): number {
  const taken = new Set([proxyPort, ...rules.map((r) => r.localPort)]);
  let port = from;
  while (taken.has(port)) port += 1;
  return port;
}
