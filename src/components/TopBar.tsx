import { PanelLeft, Pause, Play, QrCode, Trash2 } from 'lucide-react';
import mark from '../assets/mark.svg';
import { ruleOf, ruleSummary } from '../features/tools';
import { getBackend } from '../lib/backend';
import { useApp } from '../store/app';
import { useCompare } from '../store/compare';
import { useUi } from '../store/ui';
import { Kbd, Tag, cx } from './ui';

const control = 'flex h-[30px] shrink-0 items-center rounded-[6px] border border-line font-mono text-[12px]';

/** What is open, in a line, for the command field of a view other than capture. */
function useSummary(): string {
  const view = useUi((s) => s.view);
  const filter = useUi((s) => s.traceFilter);
  const rules = useApp((s) => s.rules);
  const selection = useUi((s) => s.toolSelection);
  const left = useCompare((s) => s.left.source);
  const right = useCompare((s) => s.right.source);
  switch (view) {
    case 'mock':
    case 'redirect':
    case 'script':
    case 'expose': {
      const found = ruleOf(rules, view, selection[view]);
      if (found) return ruleSummary(found);
      const count = rules ? { mock: rules.mocks, redirect: rules.redirects, script: rules.scripts, expose: rules.exposedPorts }[view].length : 0;
      const noun = view === 'expose' ? 'exposed port' : view;
      return count === 0 ? `no ${noun} yet` : `${count} ${noun}${count === 1 ? '' : 's'}`;
    }
    case 'diff': {
      // A side loaded from a flow says so as "Response #12 · GET https://…".
      const ids = [left, right].map((source) => /#\d+/.exec(source)?.[0]).filter(Boolean);
      return ids.length > 0 ? ids.join(' ') : 'two JSON bodies';
    }
    case 'connect':
      return 'mac · android · ios · agents';
    default: {
      const text = filter.text.trim();
      return [text && `"${text}"`, filter.tags.length ? filter.tags.join(' ') : 'all tags', filter.levels.length ? filter.levels.join(' ') : null, filter.showRequests ? 'lines and flows' : 'lines only'].filter(Boolean).join(' · ');
    }
  }
}

/** The proxy's address with its state. Two targets: the IP alone, or the whole address when the port is clicked. */
function Address({ withState }: { withState: boolean }) {
  const status = useApp((s) => s.status);
  const isMock = useApp((s) => s.isMock);
  const showToast = useUi((s) => s.showToast);
  const capturing = status?.capturing ?? false;
  const ip = status?.addresses[0] ?? '127.0.0.1';
  const address = status ? `${ip}:${status.port}` : '';

  const copy = (text: string) => {
    void navigator.clipboard.writeText(text).then(
      () => showToast(`Copied ${text}`),
      () => showToast('Could not copy to the clipboard'),
    );
  };

  const state = status?.running ? (capturing ? 'listening' : 'paused') : 'starting';
  return (
    <div className={cx(control, 'min-w-0 gap-[7px] px-2.5')}>
      <span role="img" aria-label={status?.error ? 'not running' : state} className={cx('h-[7px] w-[7px] shrink-0 rounded-full', status?.error ? 'bg-err' : status?.running ? (capturing ? 'bg-signal-dot' : 'bg-warn') : 'bg-faint')} />
      {status?.error ? (
        <span className="max-w-[320px] truncate text-err" title={status.error}>
          {status.error}
        </span>
      ) : (
        <>
          {(withState || !status?.running) && <span className="text-faint">{state}</span>}
          {status?.running && (
            <span className="whitespace-nowrap">
              <button type="button" className="rounded-[3px] hover:bg-tint" title={`Copy ${ip}`} aria-label={`Copy the IP address ${ip}`} onClick={() => copy(ip)}>
                {ip}
              </button>
              :
              <button type="button" className="rounded-[3px] hover:bg-tint" title={`Copy ${address}`} aria-label={`Copy the proxy address ${address}`} onClick={() => copy(address)}>
                {status.port}
              </button>
            </span>
          )}
        </>
      )}
      {isMock && <span className="shrink-0 rounded-[3px] border border-warn/45 px-1 text-[10px] text-warn">mock data</span>}
    </div>
  );
}

export function TopBar() {
  const view = useUi((s) => s.view);
  const setView = useUi((s) => s.setView);
  const commandOpen = useUi((s) => s.commandOpen);
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  const openToolView = useUi((s) => s.openToolView);
  const sourcesVisible = useUi((s) => s.sourcesVisible);
  const toggleSources = useUi((s) => s.toggleSources);
  const capturing = useApp((s) => s.status?.capturing ?? false);
  const setCapturing = useApp((s) => s.setCapturing);
  const summary = useSummary();

  const clearAll = async () => (await getBackend()).clearFlows();

  return (
    // The whole bar drags the window in Tauri; interactive children opt out. The first
    // 84px stay empty for the traffic lights, which macOS draws over the bar.
    <header data-tauri-drag-region className="flex h-[49px] shrink-0 items-center gap-3.5 border-b border-line bg-panel pr-3.5 pl-[84px]">
      <div data-tauri-drag-region className="flex shrink-0 items-center gap-2">
        <img src={mark} alt="" width={22} height={22} draggable={false} className="pointer-events-none" />
        <span data-tauri-drag-region className="text-[14px] font-semibold tracking-[-0.01em]">
          proxyboy
        </span>
        {/* Only capture has the sources column. */}
        {view === 'capture' && (
          <button
            type="button"
            title={`${sourcesVisible ? 'Hide' : 'Show'} the sources column (⌥⌘S)`}
            aria-label={`${sourcesVisible ? 'Hide' : 'Show'} the sources column`}
            aria-pressed={sourcesVisible}
            onClick={toggleSources}
            className={cx(control, 'ml-1.5 w-[30px] justify-center hover:bg-hover hover:text-fg', sourcesVisible ? 'text-fg' : 'text-muted')}
          >
            <PanelLeft size={14} />
          </button>
        )}
      </div>

      <div data-tauri-drag-region className="flex min-w-0 flex-1 justify-center">
        <button
          type="button"
          aria-label="Open the command bar"
          aria-haspopup="dialog"
          aria-expanded={commandOpen}
          onClick={() => setCommandOpen(true)}
          className="flex h-[30px] w-full max-w-[680px] min-w-0 items-center gap-2.5 rounded-[6px] border border-strong bg-bg px-2.5 text-left font-mono text-[12px] text-faint"
        >
          <span className="font-semibold text-signal-fg">›</span>
          {view === 'capture' ? (
            <span className="min-w-0 flex-1 truncate">mock, redirect, script, expose, diff, trace, find…</span>
          ) : (
            <>
              <Tag size={12}>{view}</Tag>
              <span className="min-w-0 flex-1 truncate text-fg">{summary}</span>
            </>
          )}
          <Kbd>⌘K</Kbd>
        </button>
      </div>

      <div className="flex min-w-0 shrink-0 items-center gap-2">
        {view === 'capture' ? (
          <>
            <button
              type="button"
              title="Pair a device"
              aria-label="Pair a device"
              onClick={() => openToolView('expose', { pair: { port: null } })}
              className={cx(control, 'w-[30px] justify-center text-muted hover:bg-hover hover:text-fg')}
            >
              <QrCode size={14} />
            </button>
            <Address withState />
            <button type="button" title={capturing ? 'Pause capture' : 'Resume capture'} aria-label={capturing ? 'Pause capture' : 'Resume capture'} onClick={() => void setCapturing(!capturing)} className={cx(control, 'w-[30px] justify-center text-muted hover:bg-hover hover:text-fg')}>
              {capturing ? <Pause size={14} /> : <Play size={14} />}
            </button>
            <button type="button" title="Clear flows and trace lines" aria-label="Clear flows and trace lines" onClick={() => void clearAll()} className={cx(control, 'w-[30px] justify-center text-muted hover:bg-hover hover:text-fg')}>
              <Trash2 size={14} />
            </button>
          </>
        ) : (
          <>
            <button type="button" onClick={() => setView('capture')} className={cx(control, 'gap-[7px] px-2.5 text-muted hover:bg-hover hover:text-fg')}>
              capture <Kbd>esc</Kbd>
            </button>
            <Address withState={false} />
          </>
        )}
      </div>
    </header>
  );
}
