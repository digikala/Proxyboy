// Runs a command of the command bar against the app: the stores, the backend, the views.
//
// CONTRACT: `runCommand` is called by the command bar with what `parseCommand` returned.

import { getBackend, isTauri } from '../lib/backend';
import { endsLikeFolder, expandHomePath, IS_WINDOWS } from '../lib/platform';
import { storedPattern, type Command } from '../lib/command';
import { matchesUrl } from '../lib/filters';
import { toHttpMessage } from '../lib/format';
import type { FlowSummary, MockRule, MockTarget, RedirectRule, Matcher, ExposedPort, Rules, ScriptRule } from '../lib/types';
import { useApp } from '../store/app';
import { useFlows } from '../store/flows';
import { useMcp } from '../store/mcp';
import { useUi } from '../store/ui';
import { errorText, useUpdate } from '../store/update';
import { extensionFor, newMockRule, newRedirectRule, newExposedPort, newScriptRule, splitHostUrl } from './drafts';
import { diffFlows } from './flowActions';
import { openTool } from './openTool';
import type { AnyRule } from './tools';

export interface RunOptions {
  /**
   * The HTTP method the rule should match, when the URL was picked from the suggestions
   * (a suggestion stands for one method). Without it the rule matches any method.
   */
  method?: string;
}

function toast(message: string): void {
  useUi.getState().showToast(message);
}

/** Does what the command says. Failures are reported in a toast, never thrown. */
export async function runCommand(command: Command, options: RunOptions = {}): Promise<void> {
  try {
    await run(command, options);
  } catch (error) {
    toast(errorText(error));
  }
}

async function run(command: Command, options: RunOptions): Promise<void> {
  const ui = useUi.getState();
  switch (command.kind) {
    case 'capture':
      return capture(command.action);
    case 'find':
      ui.setView('capture');
      if (command.text) ui.setTextFilter({ enabled: true, field: 'any', op: 'contains', text: command.text });
      ui.setFindOpen(true);
      // The row mounts with this render; its input exists on the next frame.
      requestAnimationFrame(() => document.getElementById('filter-text')?.focus());
      return;
    case 'jump':
      if (useFlows.getState().byId.has(command.id)) ui.openFlow(command.id);
      else toast(`No flow #${command.id}`);
      return;
    case 'mock':
      if (command.url === null) return openTool('mock');
      return command.path === null ? mockFromCapture(command.url, options.method) : mockFromPath(command.url, command.path, options.method);
    case 'redirect':
      if (command.url === null || command.to === null) return openTool('redirect');
      return redirect(command.url, command.to, options.method);
    case 'script':
      if (command.url === null) return openTool('script');
      return script(command.url, options.method);
    case 'expose':
      if (command.port === null) return openTool('expose');
      return expose(command.port, command.host, command.hostPort);
    case 'pair':
      // The pair panel picks a paired-only port, and offers to make one when there is none.
      return ui.openToolView('expose', { pair: { port: command.port } });
    case 'diff':
      return diff(command.a, command.b);
    case 'trace':
      ui.setTraceFilter({ text: command.text });
      ui.setView('trace');
      return;
    case 'connect':
      return ui.openConnect(command.card ?? undefined);
    case 'skip':
      if (command.host === null) return ui.openConnect('skip');
      return skip(command.host);
    case 'delegate':
      return delegate(command.on);
    case 'settings':
      return ui.openConnect('settings');
    case 'theme':
      return ui.setTheme(command.theme);
    case 'layout':
      return ui.setDetailLayout(command.layout);
    case 'sources':
      return ui.toggleSources();
    case 'follow':
      return ui.setFollow(command.on);
    case 'update':
      return checkForUpdate();
  }
}

async function capture(action: 'show' | 'pause' | 'resume' | 'clear'): Promise<void> {
  useUi.getState().setView('capture');
  if (action === 'pause' || action === 'resume') {
    await useApp.getState().setCapturing(action === 'resume');
  } else if (action === 'clear') {
    // Clears the trace lines too: the engine keeps them with the flows.
    await (await getBackend()).clearFlows();
  }
}

// ---------------------------------------------------------------- rules

function matcher(url: string, method: string | undefined): Matcher {
  return { url: storedPattern(url), method: method ?? 'ANY', mode: 'wildcard', includeSubpaths: false };
}

/** How a rule's match reads in a toast: `GET *://api.shop.test/v1/home`. */
function described(rule: { matcher: Matcher }): string {
  return `${rule.matcher.method} ${rule.matcher.url}`;
}

/**
 * Saves a new rule first in its tool's list, switched on, with the tool's own switch on
 * too: a typed command is meant to apply. First, because the first enabled rule that
 * matches wins, so the rule just made takes over from older ones for the same URL.
 * Resolves to false when the save failed; the store has said why.
 */
async function addRule(found: AnyRule): Promise<boolean> {
  const { rules, saveRules } = useApp.getState();
  if (!rules) {
    toast('The rules are not loaded yet');
    return false;
  }
  let next: Rules;
  switch (found.tool) {
    case 'mock':
      next = { ...rules, mocksEnabled: true, mocks: [found.rule, ...rules.mocks] };
      break;
    case 'redirect':
      next = { ...rules, redirectsEnabled: true, redirects: [found.rule, ...rules.redirects] };
      break;
    case 'script':
      next = { ...rules, scriptsEnabled: true, scripts: [found.rule, ...rules.scripts] };
      break;
    case 'expose':
      next = { ...rules, exposedPortsEnabled: true, exposedPorts: [found.rule, ...rules.exposedPorts] };
      break;
  }
  await saveRules(next);
  // A failed save puts the rules back as the engine has them.
  const saved = useApp.getState().rules;
  const lists: { id: string }[][] = saved ? [saved.mocks, saved.redirects, saved.scripts, saved.exposedPorts] : [];
  return lists.some((list) => list.some((rule) => rule.id === found.rule.id));
}

/** Saves the rule, opens its tool at it and says what now happens. */
async function addAndOpen(found: AnyRule, message: string): Promise<void> {
  if (!(await addRule(found))) return;
  openTool(found.tool, found.rule.id);
  toast(message);
}

/** The newest completed flow the matcher takes, or null. */
function newestMatching(m: Matcher): FlowSummary | null {
  const { byId, order } = useFlows.getState();
  for (let i = order.length - 1; i >= 0; i -= 1) {
    const flow = byId.get(order[i]);
    if (!flow || flow.state !== 'completed' || flow.status === null) continue;
    if (m.method !== 'ANY' && flow.method.toUpperCase() !== m.method.toUpperCase()) continue;
    if (matchesUrl(m.url, m.mode, m.includeSubpaths, flow.url)) return flow;
  }
  return null;
}

async function mockFromCapture(url: string, method: string | undefined): Promise<void> {
  const backend = await getBackend();
  const rule: MockRule = { ...newMockRule(), matcher: matcher(url, method) };
  const flow = newestMatching(rule.matcher);
  const detail = flow ? await backend.getFlow(flow.id) : null;
  // Nothing captured for it yet: the file starts empty, to be written in the editor.
  const content = detail && detail.status !== null ? toHttpMessage(detail) : '';
  let path: string;
  try {
    path = await backend.writeMockFile(rule.id, content, extensionFor(content));
  } catch (error) {
    toast(`Could not save the mock's file: ${errorText(error)}`);
    return;
  }
  const from = detail && detail.status !== null ? `the answer of #${detail.id}` : 'an empty file, for now';
  await addAndOpen({ tool: 'mock', rule: { ...rule, target: { kind: 'file', path, managed: true } } }, `Mock on: ${described(rule)} answers with ${from}`);
}

/**
 * The engine reads a mock's path as it is: it does not expand `~`. So a leading `~` is
 * replaced with the home folder here, where it is known (not in the browser mock).
 */
async function expandHome(path: string): Promise<string> {
  if (!isTauri || expandHomePath(path, '', IS_WINDOWS) === path) return path;
  const { homeDir } = await import('@tauri-apps/api/path');
  return expandHomePath(path, await homeDir(), IS_WINDOWS);
}

/**
 * File or folder. The engine serves a folder by looking the rest of the request's path up
 * inside it, and a file as the whole answer. A path ending in `/` is a folder; otherwise
 * the file is read: one that reads is a file, one the system says is a directory is a
 * folder. A path that does not exist yet is a file when its last part has an extension.
 */
async function mockTarget(path: string): Promise<MockTarget> {
  if (endsLikeFolder(path, IS_WINDOWS)) return { kind: 'directory', path: path.length > 1 ? path.replace(IS_WINDOWS ? /[\\/]+$/ : /\/+$/, '') : path };
  try {
    await (await getBackend()).readTextFile(path);
    return { kind: 'file', path, managed: false };
  } catch (error) {
    if (/is a directory|os error 21/i.test(errorText(error))) return { kind: 'directory', path };
    const name = path.slice(path.lastIndexOf('/') + 1);
    return name.includes('.') ? { kind: 'file', path, managed: false } : { kind: 'directory', path };
  }
}

async function mockFromPath(url: string, typed: string, method: string | undefined): Promise<void> {
  const target = await mockTarget(await expandHome(typed.trim()));
  const rule: MockRule = { ...newMockRule(), matcher: matcher(url, method), target };
  const from = target.kind === 'directory' ? `files in ${target.path}` : target.path;
  await addAndOpen({ tool: 'mock', rule }, `Mock on: ${described(rule)} answers from ${from}`);
}

async function redirect(url: string, to: string, method: string | undefined): Promise<void> {
  const text = to.trim();
  // `localhost:3000` is split like a URL: host localhost, port 3000.
  const split = splitHostUrl({ ...newRedirectRule(), matcher: matcher(url, method), toHost: text });
  const rule: RedirectRule = { ...split, toHost: split.toHost.trim(), toPath: split.toPath.trim(), toQuery: split.toQuery.trim().replace(/^\?/, '') };
  if (!rule.toHost) {
    toast('Say where to send the requests: a host, host:port or a URL');
    return;
  }
  await addAndOpen({ tool: 'redirect', rule }, `Redirect on: ${described(rule)} → ${text}`);
}

async function script(url: string, method: string | undefined): Promise<void> {
  const rule: ScriptRule = { ...newScriptRule(), matcher: matcher(url, method) };
  await addAndOpen({ tool: 'script', rule }, `Script on: ${described(rule)} runs the starter script`);
}

async function expose(port: number, host: string | null, hostPort: number | null): Promise<void> {
  const { rules, status } = useApp.getState();
  if (status && port === status.port) {
    toast(`Port ${port} is used by the proxy itself`);
    return;
  }
  const taken = rules?.exposedPorts.find((rule) => rule.localPort === port);
  if (taken) {
    toast(`Port ${port} is already exposed${taken.enabled ? '' : ' (switched off)'}`);
    return;
  }
  const base = newExposedPort();
  // Any host: each request names its server, and only paired devices may use the port.
  const rule: ExposedPort =
    host === null
      ? { ...base, localPort: port, anyDomain: true, pairedOnly: true }
      : { ...base, localPort: port, remoteHost: host.trim(), remotePort: hostPort ?? 443 };
  const message = host === null ? `Exposed port :${port} → any host, paired devices only` : `Exposed port :${port} → ${rule.remoteHost}:${rule.remotePort}`;
  await addAndOpen({ tool: 'expose', rule }, message);
}

// ---------------------------------------------------------------- the rest

async function diff(a: number | null, b: number | null): Promise<void> {
  const ui = useUi.getState();
  if (a !== null && b !== null) {
    const { byId } = useFlows.getState();
    const missing = [a, b].filter((id) => !byId.has(id));
    if (missing.length > 0) {
      toast(missing.length === 2 ? `No flows #${a} and #${b}` : `No flow #${missing[0]}`);
      return;
    }
    return diffFlows([a, b], 'response');
  }
  if (ui.selected.size === 2) return diffFlows([...ui.selected], 'response');
  ui.setView('diff');
}

async function skip(typed: string): Promise<void> {
  const { settings, saveSettings } = useApp.getState();
  const name = typed.trim().replace(/:\d+$/, '');
  if (!settings) {
    toast('The settings are not loaded yet');
    return;
  }
  if (settings.sslExclude.includes(name)) {
    toast(`${name} is already skipped`);
    return;
  }
  await saveSettings({ ...settings, sslExclude: [...settings.sslExclude, name] });
  // saveSettings reports its own failure and then leaves the settings as they were.
  if (useApp.getState().settings?.sslExclude.includes(name)) toast(`${name} is skipped: left encrypted from now on`);
}

async function delegate(on: boolean): Promise<void> {
  const mcp = useMcp.getState();
  if (!mcp.status) await mcp.load();
  const current = useMcp.getState().status;
  const status = await mcp.savePrefs({ enabled: on, port: current?.port ?? 9191 });
  if (!on) toast('AI agents: off');
  else if (status.error) toast(`AI agents could not start: ${status.error}`);
  else if (status.running) toast(`AI agents connect at ${status.url}`);
  else toast('AI agents: not running');
}

async function checkForUpdate(): Promise<void> {
  const update = useUpdate.getState();
  if (!update.prefs) await update.load();
  const endpoint = useUpdate.getState().prefs?.endpoint ?? '';
  if (!endpoint) {
    toast('No update address is set. Type "settings" and see Updates and look.');
    return;
  }
  toast('Checking for an update…');
  let check;
  try {
    check = await update.checkNow(endpoint);
  } catch (error) {
    toast(`Update check failed: ${errorText(error)}`);
    return;
  }
  if (check.updateAvailable) {
    useUi.getState().openDialog({ kind: 'update' });
    return;
  }
  toast(check.latestVersion === null ? `Proxyboy ${check.currentVersion} is up to date: the server has no release yet` : `Proxyboy ${check.currentVersion} is up to date`);
}
