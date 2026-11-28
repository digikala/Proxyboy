import { useCallback, useRef, useState } from 'react';
import type { ExposedPort, ExposedTarget } from '../../lib/types';
import { LiveChip } from '../../components/ui';
import { useApp } from '../../store/app';
import { useDevices } from '../../store/devices';
import { useUi, type ToolRequest } from '../../store/ui';
import { newExposedPort } from '../drafts';
import { RuleScreen } from '../rules/RuleScreen';
import { useRuleEditor, type RuleToolSpec } from '../rules/useRuleEditor';
import { exposeProblem, freePort, normalizeExpose, portState, reachLine, reachOf, rowLine, type Reach } from './exposeParts';
import { HowTheAppCallsIt } from './HowTheAppCallsIt';
import { PairPanel } from './PairPanel';
import { Advanced, MoreDomains, ThePort } from './ThePort';

const SPEC: RuleToolSpec<ExposedPort> = {
  tool: 'expose',
  // Rules saved by earlier versions lack the newer fields.
  list: (rules) => rules.exposedPorts.map((rule) => ({ ...rule, targetHeader: rule.targetHeader ?? '', targets: rule.targets ?? [], anyDomain: rule.anyDomain ?? false, pairedOnly: rule.pairedOnly ?? false })),
  withList: (rules, exposedPorts) => ({ ...rules, exposedPorts }),
  enabled: (rules) => rules.exposedPortsEnabled,
  withEnabled: (rules, exposedPortsEnabled) => ({ ...rules, exposedPortsEnabled }),
  // A new port starts on the first number from 4000 up that nothing else listens on, so it can be saved as it is once it has a host.
  create: () => {
    const { rules, settings } = useApp.getState();
    const rule = newExposedPort();
    return { ...rule, localPort: freePort(rules?.exposedPorts ?? [], settings?.port, rule.localPort) };
  },
};

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Exposed ports: a local port that stands in for a remote server, with the pair panel beside it. */
export function ExposeScreen() {
  const listeners = useApp((s) => s.status?.exposedListeners);
  const addresses = useApp((s) => s.status?.addresses);
  const networks = useApp((s) => s.status?.networks);
  const proxyPort = useApp((s) => s.settings?.port);
  const deviceCount = useDevices((s) => s.list?.devices.length ?? 0);

  /** "Several, picked by a header" was chosen: it stays chosen while the domain table is empty. */
  const [several, setSeveral] = useState(false);
  /** The domains of a port switched to "One host", so switching back brings them back. */
  const stashed = useRef<ExposedTarget[] | null>(null);
  /** The `pair` command asked for the pair panel. */
  const [focusPair, setFocusPair] = useState(false);

  const onRequest = (request: ToolRequest) => {
    if (!request.pair) return;
    const { showToast } = useUi.getState();
    const all = useApp.getState().rules?.exposedPorts ?? [];
    const named = request.pair.port === null ? undefined : all.find((rule) => rule.localPort === request.pair!.port);
    if (request.pair.port !== null && !named) showToast(`Nothing is exposed on port ${request.pair.port}`);
    const pick = named ?? all.find((rule) => rule.pairedOnly && rule.enabled) ?? all.find((rule) => rule.pairedOnly);
    if (pick) editor.select(pick.id);
    else if (all.length === 0) {
      // No port at all: start the one the old Pair dialog offered, for the user to save.
      editor.create();
      editor.edit({ localPort: freePort(all, proxyPort), anyDomain: true, pairedOnly: true });
    }
    setFocusPair(true);
  };

  const editor = useRuleEditor(SPEC, {
    validate: (draft) => {
      const { rules, settings } = useApp.getState();
      return exposeProblem(draft, rules ? SPEC.list(rules) : [], settings?.port);
    },
    // Hosts pasted as URLs are split on blur, but ⌘S may come while the field still has the focus.
    prepare: async (draft) => normalizeExpose(draft),
    onShow: (rule) => {
      setSeveral(rule !== null && reachOf(rule) === 'several');
      stashed.current = null;
    },
    onRequest,
  });
  const draft = editor.draft;
  const onFocused = useCallback(() => setFocusPair(false), []);

  const reach: Reach | null = draft ? (draft.anyDomain ? 'any' : several || draft.targets.length > 0 ? 'several' : 'one') : null;
  const setReach = (next: Reach) => {
    if (!draft || next === reach) return;
    if (next === 'any') {
      // An open port that reaches any server is the risky combination, so pairing comes on with it.
      editor.edit({ anyDomain: true, pairedOnly: true });
    } else if (next === 'one') {
      if (draft.targets.length > 0) stashed.current = draft.targets;
      setSeveral(false);
      editor.edit({ anyDomain: false, targets: [] });
    } else {
      const targets = draft.targets.length > 0 ? draft.targets : (stashed.current ?? [{ name: '', host: '', port: 443 }]);
      setSeveral(true);
      editor.edit({ anyDomain: false, targets });
    }
  };

  const states = editor.rules.map((rule) => portState(rule, editor.toolEnabled, listeners));
  const open = states.filter((state) => state.kind === 'open' || state.kind === 'warn').length;

  return (
    <RuleScreen
      editor={editor}
      title="Exposed ports"
      description="A local port that stands in for a remote server. No certificate needed on the device."
      noun="exposed port"
      command="expose <port> → <host | any>"
      row={(rule) => {
        const state = portState(rule, editor.toolEnabled, listeners);
        return {
          match: `localhost:${rule.localPort}`,
          target: rowLine(rule),
          state:
            state.kind === 'err' ? (
              <span className="text-err" title={state.reason}>
                not open
              </span>
            ) : state.kind === 'warn' ? (
              <span className="text-warn" title={state.reason}>
                warning
              </span>
            ) : state.kind === 'starting' ? (
              <span title="Opening the port">…</span>
            ) : undefined,
        };
      }}
      heading={(rule) => (
        <>
          :{rule.localPort || '?'} <span className="text-faint">→</span> {reachLine(rule)}
        </>
      )}
      counted="flows"
      chip={(rule, count) => {
        const state = portState(rule, editor.toolEnabled, listeners);
        switch (state.kind) {
          case 'open':
            return <LiveChip small>open · {plural(count, 'flow', 'flows')}</LiveChip>;
          case 'warn':
            return (
              <LiveChip small tone="warn" title={`${state.reason}. Requests to this port will fail until the remote host is corrected.`} className="max-w-full">
                <span className="truncate">open · {state.reason}</span>
              </LiveChip>
            );
          case 'err':
            return (
              <LiveChip small tone="err" title={state.reason} className="max-w-full">
                <span className="truncate">not open · {state.reason}</span>
              </LiveChip>
            );
          case 'starting':
            return <span className="rounded-[3px] border border-strong px-2 py-0.5 font-mono text-[11px] text-faint">opening…</span>;
          case 'off':
            return <span className="rounded-[3px] border border-strong px-2 py-0.5 font-mono text-[11px] text-faint">{rule.enabled ? 'off: all exposed ports are switched off' : 'off'}</span>;
        }
      }}
      status={`${plural(open, 'port', 'ports')} open · ${plural(deviceCount, 'device', 'devices')} paired`}
      rail={draft && <PairPanel editor={editor} focus={focusPair} onFocused={onFocused} />}
      railWidth={340}
    >
      {draft && reach && (
        <>
          <ThePort rule={draft} reach={reach} onReach={setReach} onChange={editor.edit} networks={networks} />
          {reach === 'several' && <MoreDomains rule={draft} onChange={editor.edit} />}
          {reach === 'any' && <HowTheAppCallsIt mac={addresses?.[0] ?? 'localhost'} port={draft.localPort} />}
          {reach !== 'any' && <Advanced key={draft.id} rule={draft} onChange={editor.edit} />}
        </>
      )}
    </RuleScreen>
  );
}
