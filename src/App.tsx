import { useEffect } from 'react';
import { CommandBar } from './components/CommandBar';
import { FindRow } from './components/FindRow';
import { FlowTable } from './components/FlowTable';
import { Inspector } from './components/Inspector';
import { LiveRules } from './components/LiveRules';
import { Sources } from './components/Sources';
import { Splitter } from './components/Splitter';
import { StatusBar, type HintSpec } from './components/StatusBar';
import { TopBar } from './components/TopBar';
import { diffWith, redirectFromFlow, scriptFromFlow, mockFromFlow } from './features/flowActions';
import { ConnectScreen } from './features/connect/ConnectScreen';
import { startMenu } from './features/menu';
import { DiffScreen } from './features/diff/DiffScreen';
import { ExposeScreen } from './features/expose/ExposeScreen';
import { RedirectScreen } from './features/redirect/RedirectScreen';
import { ScriptingScreen } from './features/scripting/ScriptingScreen';
import { MockScreen } from './features/mock/MockScreen';
import { TraceScreen } from './features/trace/TraceScreen';
import { UpdateDialog } from './features/UpdateDialog';
import { getBackend } from './lib/backend';
import type { FlowSummary } from './lib/types';
import { syncWindowTheme } from './lib/theme';
import { useApp } from './store/app';
import { useDeepSearch, useVisibleFlows } from './store/derived';
import { useDevices } from './store/devices';
import { startFlowStream, useFlows } from './store/flows';
import { useUi } from './store/ui';
import { useMcp } from './store/mcp';
import { startAutomaticUpdateChecks, useUpdate } from './store/update';

function Dialogs() {
  const dialog = useUi((s) => s.dialog);
  const openDialog = useUi((s) => s.openDialog);
  return dialog?.kind === 'update' ? <UpdateDialog onClose={() => openDialog(null)} /> : null;
}

/** A table with the inspector beside or below it, or alone: by the layout, or until a row is chosen once the inspector was closed. */
function WithInspector({ table }: { table: React.ReactNode }) {
  const detailLayout = useUi((s) => s.detailLayout);
  const detailClosed = useUi((s) => s.detailClosed);
  if (detailLayout === 'hidden') return <>{table}</>;
  const beside = detailLayout === 'right';
  return (
    <Splitter
      key={detailLayout}
      direction={beside ? 'row' : 'column'}
      fixed="second"
      initial={beside ? 416 : 380}
      min={beside ? 300 : 160}
      // In a small window the table keeps this much, and the inspector gives way.
      minOther={beside ? 380 : 120}
      storageKey={`inspector-${detailLayout}`}
      first={table}
      // Closed, the table stays where it is in the tree: it keeps its scroll position and sort.
      second={detailClosed ? null : <Inspector />}
    />
  );
}

const plural = (count: number, one: string) => `${count} ${count === 1 ? one : `${one}s`}`;

/** The keys every view of flows has, as the status bar's buttons. */
function useListHints(): HintSpec[] {
  const view = useUi((s) => s.view);
  const setFindOpen = useUi((s) => s.setFindOpen);
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  return [
    { keys: '⌘K', does: 'command', onClick: () => setCommandOpen(true) },
    {
      keys: '⌘F',
      does: 'find',
      onClick: () => {
        if (view === 'capture') setFindOpen(true);
        requestAnimationFrame(() => document.getElementById('filter-text')?.focus());
      },
    },
  ];
}

/** The home view: what is live, the sources, the flows and the one that is selected. */
function Capture() {
  const flows = useVisibleFlows();
  const sourcesVisible = useUi((s) => s.sourcesVisible);
  const total = useFlows((s) => s.order.length);
  const lines = useFlows((s) => s.traceLines.size);
  const selectedCount = useUi((s) => s.selected.size);
  const capturing = useApp((s) => s.status?.capturing);
  const setCapturing = useApp((s) => s.setCapturing);
  const hints = useListHints();
  if (capturing !== undefined) hints.push({ keys: 'space', does: capturing ? 'pause' : 'resume', onClick: () => void setCapturing(!capturing) });
  hints.push({ keys: '⌘⌫', does: 'clear', onClick: () => void getBackend().then((b) => b.clearFlows()) });
  const work = <WithInspector table={<FlowTable flows={flows} />} />;
  return (
    <>
      <LiveRules />
      <FindRow />
      <div className="min-h-0 flex-1"><Splitter direction="row" fixed="first" initial={228} min={160} max={420} minOther={640} storageKey="sources" first={sourcesVisible ? <Sources /> : null} second={work} /></div>
      <StatusBar hints={hints} follow>
        {selectedCount > 1 && `${selectedCount} selected · `}
        {flows.length === total ? plural(total, 'flow') : `${flows.length} of ${plural(total, 'flow')}`} · {plural(lines, 'trace line')} · kept in memory until you quit
      </StatusBar>
    </>
  );
}

function View() {
  useDeepSearch();
  const view = useUi((s) => s.view);
  switch (view) {
    case 'capture':
      return <Capture />;
    case 'trace':
      return <TraceScreen />;
    case 'diff':
      return <DiffScreen />;
    case 'connect':
      return <ConnectScreen />;
    case 'expose':
      return <ExposeScreen />;
    case 'mock':
      return <MockScreen />;
    case 'redirect':
      return <RedirectScreen />;
    case 'script':
      return <ScriptingScreen />;
  }
}

/** Whether a key press is typing: then it belongs to the field and not to the window. */
function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  return !!el?.closest('input, textarea, select, [contenteditable="true"], .cm-editor');
}

/**
 * ⌥ and a letter: a verb for the focused flow. By the key's place on the keyboard
 * (`event.code`), because with Option held macOS reports another character as the key.
 */
const FLOW_KEYS: Record<string, (flow: FlowSummary) => unknown> = {
  KeyS: mockFromFlow,
  KeyR: redirectFromFlow,
  KeyW: scriptFromFlow,
  KeyD: diffWith,
};

function useGlobalShortcuts() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const ui = useUi.getState();
      const mod = e.metaKey || e.ctrlKey;
      const target = e.target as HTMLElement | null;
      if (mod && e.key === 'k') {
        e.preventDefault();
        if (ui.dialog === null) ui.setCommandOpen(!ui.commandOpen);
      } else if (ui.commandOpen) {
        // The command bar has the keyboard; it handles its own keys, Escape included.
      } else if (e.altKey && !mod && !e.shiftKey && e.code in FLOW_KEYS) {
        // With Option held, a letter typed into a field is a character of its own.
        // Only where flows are listed: on a tool's screen the focused flow is out of sight.
        if (isTyping(target) || ui.dialog !== null || (ui.view !== 'capture' && ui.view !== 'trace')) return;
        // Flows and trace lines share one id sequence: only a flow has these verbs.
        const flow = ui.focusedId === null ? undefined : useFlows.getState().byId.get(ui.focusedId);
        if (!flow) return;
        e.preventDefault();
        void FLOW_KEYS[e.code](flow);
      } else if (mod && e.key === 'f') {
        // Cmd+F inside a code view belongs to its own search panel.
        if (target?.closest('.cm-editor')) return;
        e.preventDefault();
        // The trace's filter field is always there; the find row has to be shown first.
        if (ui.view === 'capture') ui.setFindOpen(true);
        requestAnimationFrame(() => document.getElementById('filter-text')?.focus());
      } else if (mod && e.key === 'Backspace') {
        // In a field this deletes to the start of the line.
        if (isTyping(target)) return;
        e.preventDefault();
        void getBackend().then((b) => b.clearFlows());
      } else if (mod && e.key === ',') {
        e.preventDefault();
        if (ui.dialog === null) ui.openConnect('settings');
      } else if (e.key === 'Escape' && ui.dialog === null) {
        // One step back at a time. A menu closes itself.
        if (document.querySelector('[role="menu"]')) return;
        if (target?.id === 'filter-text') {
          if (ui.view === 'trace') {
            ui.setTraceFilter({ text: '' });
          } else {
            ui.setTextFilter({ text: '' });
            ui.closeFind();
          }
        } else if (target?.closest('.cm-editor')) {
          // A code editor uses Escape itself, to close what it has open.
        } else if (target && isTyping(target)) {
          // First out of the field; the next Escape leaves the view.
          target.blur();
        } else if (ui.view !== 'capture') {
          ui.setView('capture');
        }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
}

export function App() {
  const toast = useUi((s) => s.toast);
  const commandOpen = useUi((s) => s.commandOpen);
  const load = useApp((s) => s.load);
  useGlobalShortcuts();

  // This Mac's networks change while the app runs (Wi-Fi, a VPN): look again when the window comes back.
  useEffect(() => {
    const refresh = () => {
      if (useApp.getState().status) void useApp.getState().refreshStatus();
    };
    window.addEventListener('focus', refresh);
    return () => window.removeEventListener('focus', refresh);
  }, []);

  useEffect(() => {
    // The page already has its theme (index.html); bring the native window in line.
    syncWindowTheme(useUi.getState().themeChoice);
    startMenu();
    void (async () => {
      try {
        await load();
        await startFlowStream();
        const { status, rules } = useApp.getState();
        const backend = await getBackend();
        backend.log(
          'info',
          `UI connected: proxy ${status?.running ? `listening on port ${status.port}` : `not running (${status?.error ?? 'unknown'})`}, ` +
            `${rules?.mocks.length ?? 0} mocks, ${rules?.redirects.length ?? 0} redirects, ${rules?.scripts.length ?? 0} scripts, ${rules?.exposedPorts.length ?? 0} exposed ports`,
        );
        // Updates are a side matter: trouble here is logged and never shown.
        useUpdate
          .getState()
          .load()
          .then(startAutomaticUpdateChecks, (error) => backend.log('error', `Could not load the update settings: ${String(error)}`));
        // The sources column names paired devices, so the list is wanted from the start.
        useDevices
          .getState()
          .load()
          .catch((error) => backend.log('error', `Could not load the paired devices: ${String(error)}`));
        useMcp
          .getState()
          .load()
          .then(
            () => {
              const mcp = useMcp.getState().status;
              if (mcp?.enabled) backend.log(mcp.error ? 'error' : 'info', mcp.error ? `MCP endpoint is not running: ${mcp.error}` : `MCP endpoint listening at ${mcp.url}`);
            },
            (error) => backend.log('error', `Could not load the MCP settings: ${String(error)}`),
          );
      } catch (error) {
        useUi.getState().showToast(`Could not reach the proxy engine: ${String(error)}`);
      }
    })();
  }, [load]);

  return (
    <div className="flex h-full flex-col">
      <TopBar />
      <View />
      {commandOpen && <CommandBar />}
      <Dialogs />
      {toast && (
        <div role="status" className="fixed bottom-12 left-1/2 z-50 max-w-[80%] -translate-x-1/2 rounded-lg border border-strong bg-menu px-3.5 py-2 text-[12px] shadow-drop">
          {toast}
        </div>
      )}
    </div>
  );
}
