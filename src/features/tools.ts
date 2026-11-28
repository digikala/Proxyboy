import type { FlowSummary, FlowTag, MockRule, RedirectRule, ProxyStatus, ExposedPort, Rules, ScriptRule } from '../lib/types';

/** The four tools whose rules act on a flow, by their verb. */
export type RuleTool = 'mock' | 'redirect' | 'script' | 'expose';

/** The verb shown for what the engine records on a flow. */
export const TOOL_OF_TAG: Record<FlowTag, RuleTool> = { mock: 'mock', redirect: 'redirect', script: 'script', expose: 'expose' };

export type AnyRule =
  | { tool: 'mock'; rule: MockRule }
  | { tool: 'redirect'; rule: RedirectRule }
  | { tool: 'script'; rule: ScriptRule }
  | { tool: 'expose'; rule: ExposedPort };

/** New rules are saved as "Untitled"; that is no name. */
export function hasName(name: string): boolean {
  const trimmed = name.trim();
  return trimmed !== '' && trimmed !== 'Untitled';
}

/** What a rule is called on screen: its name when it was given one, otherwise what it matches. */
export function ruleTitle(found: AnyRule): string {
  if (hasName(found.rule.name)) return found.rule.name.trim();
  return found.tool === 'expose' ? `:${found.rule.localPort}` : found.rule.matcher.url;
}

function findRule(rules: Rules, tool: RuleTool, id: string): AnyRule | null {
  switch (tool) {
    case 'mock': {
      const rule = rules.mocks.find((r) => r.id === id);
      return rule ? { tool, rule } : null;
    }
    case 'redirect': {
      const rule = rules.redirects.find((r) => r.id === id);
      return rule ? { tool, rule } : null;
    }
    case 'script': {
      const rule = rules.scripts.find((r) => r.id === id);
      return rule ? { tool, rule } : null;
    }
    case 'expose': {
      const rule = rules.exposedPorts.find((r) => r.id === id);
      return rule ? { tool, rule } : null;
    }
  }
}

export interface AppliedRule {
  tool: RuleTool;
  ruleId: string | null;
  /** Null when the rule has been deleted since, or the rules are not loaded yet. */
  found: AnyRule | null;
}

/** The rules that touched a flow, in the order they did. */
export function appliedRules(flow: Pick<FlowSummary, 'tags' | 'ruleIds'>, rules: Rules | null): AppliedRule[] {
  return flow.tags.map((tag, index) => {
    const tool = TOOL_OF_TAG[tag];
    const ruleId = flow.ruleIds[index] ?? null;
    return { tool, ruleId, found: rules && ruleId !== null ? findRule(rules, tool, ruleId) : null };
  });
}

export interface LivePort {
  port: number;
  ruleId: string;
  /** Why the port could not open. */
  error: string | null;
  /** The port is open but its requests will fail. */
  warning: string | null;
}

export interface LiveRules {
  mock: number;
  redirect: number;
  script: number;
  ports: LivePort[];
}

/** What is switched on right now: a tool that is off as a whole has nothing live. */
export function liveRules(rules: Rules | null, status: ProxyStatus | null): LiveRules {
  if (!rules) return { mock: 0, redirect: 0, script: 0, ports: [] };
  const on = (enabled: boolean, list: { enabled: boolean }[]) => (enabled ? list.filter((rule) => rule.enabled).length : 0);
  const listeners = new Map((status?.exposedListeners ?? []).map((listener) => [listener.ruleId, listener]));
  return {
    mock: on(rules.mocksEnabled, rules.mocks),
    redirect: on(rules.redirectsEnabled, rules.redirects),
    script: on(rules.scriptsEnabled, rules.scripts),
    ports: rules.exposedPortsEnabled
      ? rules.exposedPorts
          .filter((rule) => rule.enabled)
          .map((rule) => ({ port: rule.localPort, ruleId: rule.id, error: listeners.get(rule.id)?.error ?? null, warning: listeners.get(rule.id)?.warning ?? null }))
      : [],
  };
}

/** Where a redirect sends to, in a line: `http://localhost:3000`, or `(same host)/v2` when only the path changes. */
export function redirectTarget(rule: RedirectRule): string {
  const scheme = rule.toScheme ? `${rule.toScheme}://` : '';
  const host = rule.toHost || '(same host)';
  const port = rule.toPort ? `:${rule.toPort}` : '';
  const query = rule.toQuery ? `?${rule.toQuery}` : '';
  return `${scheme}${host}${port}${rule.toPath}${query}`;
}

/** What a mock answers with, in a word or two: the file's name, or the folder's with a slash. */
export function mockTarget(rule: MockRule): string {
  const name = rule.target.path.replace(/\/+$/, '').split('/').pop() ?? '';
  if (rule.target.kind === 'directory') return name ? `${name}/` : 'a folder';
  return name || 'a new file';
}

/** A rule in one line, for the command field of its tool's screen: `api.shop.test/v1/home → home.json`. */
export function ruleSummary(found: AnyRule): string {
  switch (found.tool) {
    case 'mock':
      return `${found.rule.matcher.url} → ${mockTarget(found.rule)}`;
    case 'redirect':
      return `${found.rule.matcher.url} → ${redirectTarget(found.rule)}`;
    case 'script':
      return hasName(found.rule.name) ? `${found.rule.matcher.url} with ${found.rule.name.trim()}` : found.rule.matcher.url;
    case 'expose':
      return `${found.rule.localPort} → ${found.rule.anyDomain ? 'any host' : found.rule.remoteHost}${found.rule.pairedOnly ? ' · paired only' : ''}`;
  }
}

/** Looks a rule up by the tool it belongs to. */
export function ruleOf(rules: Rules | null, tool: RuleTool, id: string | null): AnyRule | null {
  return rules && id !== null ? findRule(rules, tool, id) : null;
}
