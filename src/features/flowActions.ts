// What can be done with a captured flow: the verbs of the inspector's buttons, the row
// menu, the command bar's "ON #id" rows and the ⌥ keys.
//
// CONTRACT: the exported names and signatures are relied on by the command bar. The code
// lives here, not in the dialogs, because the dialogs are being replaced by screens.

import { getBackend } from '../lib/backend';
import { prettyJson, toHttpMessage } from '../lib/format';
import type { FlowDetail, FlowSummary, MockRule, RedirectRule, Matcher, ScriptRule } from '../lib/types';
import { useCompare, type CompareSide } from '../store/compare';
import { useUi } from '../store/ui';
import { newMockRule, newRedirectRule, newScriptRule } from './drafts';

/** Matches the flow's own URL: its scheme, host and path, for its method. */
function matcherFor(flow: FlowSummary): Matcher {
  const pathname = flow.path.split('?')[0];
  // Trailing * so the rule keeps matching when query parameters change.
  return { url: `${flow.scheme}://${flow.host}${pathname}*`, method: flow.method, mode: 'wildcard', includeSubpaths: false };
}

/** Opens a new mock filled with the flow's captured answer, not saved yet. */
export async function mockFromFlow(flow: FlowSummary): Promise<void> {
  const backend = await getBackend();
  const detail = await backend.getFlow(flow.id);
  // No name: the screen then titles the rule by what it matches.
  const rule: MockRule = { ...newMockRule(), matcher: matcherFor(flow) };
  const content = detail && detail.status !== null ? toHttpMessage(detail) : 'HTTP/1.1 200 OK\ncontent-type: application/json\n\n{}\n';
  useUi.getState().openToolView('mock', { draft: { tool: 'mock', rule, content } });
}

/** Opens a new redirect for the flow's host, not saved yet. */
export function redirectFromFlow(flow: FlowSummary): void {
  const rule: RedirectRule = { ...newRedirectRule(), matcher: matcherFor(flow), toScheme: flow.scheme };
  useUi.getState().openToolView('redirect', { draft: { tool: 'redirect', rule } });
}

/** Opens a new script for the flow's URL with the starter script, not saved yet. */
export function scriptFromFlow(flow: FlowSummary): void {
  const rule: ScriptRule = { ...newScriptRule(), matcher: matcherFor(flow) };
  useUi.getState().openToolView('script', { draft: { tool: 'script', rule } });
}

/** One side of Diff, filled with a body of the flow. */
function diffSide(flow: FlowDetail, part: 'request' | 'response'): CompareSide {
  const body = part === 'request' ? flow.requestBody : flow.responseBody;
  return { text: prettyJson(body?.text ?? ''), source: `${part === 'request' ? 'Request' : 'Response'} #${flow.id} · ${flow.method} ${flow.url}` };
}

/** Opens Diff with the bodies of two flows side by side, the older one on the left. */
export async function diffFlows(ids: number[], part: 'request' | 'response'): Promise<void> {
  const backend = await getBackend();
  const [first, second] = [...ids].sort((a, b) => a - b);
  const [a, b] = await Promise.all([backend.getFlow(first), backend.getFlow(second)]);
  if (!a || !b) {
    useUi.getState().showToast(!a && !b ? 'These flows are no longer captured' : `Flow #${a ? second : first} is no longer captured`);
    return;
  }
  useCompare.getState().loadBoth(diffSide(a, part), diffSide(b, part));
  useUi.getState().setView('diff');
}

/**
 * `diff with…` on one flow: its answer goes on the left side and Diff opens, waiting for
 * the other side. With exactly two flows selected in the table, those two are compared.
 */
export async function diffWith(flow: FlowSummary): Promise<void> {
  const ui = useUi.getState();
  if (ui.selected.size === 2) return diffFlows([...ui.selected], 'response');
  const detail = await (await getBackend()).getFlow(flow.id);
  if (!detail) {
    ui.showToast(`Flow #${flow.id} is no longer captured`);
    return;
  }
  useCompare.getState().load('left', diffSide(detail, 'response'));
  ui.setView('diff');
}
