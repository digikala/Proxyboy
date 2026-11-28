import { useCallback, useState } from 'react';
import { PanelLeft, Pause, Play, QrCode, Trash2 } from 'lucide-react';
import mark from '../assets/mark.svg';
import { ruleOf, ruleSummary } from '../features/tools';
import { getBackend } from '../lib/backend';
import { networkName } from '../lib/networks';
import { useApp } from '../store/app';
import { useCompare } from '../store/compare';
import { useUi } from '../store/ui';
import { ContextMenu, type MenuItem } from './ContextMenu';
import { Kbd, Tag, cx } from './ui';
import { IS_WINDOWS, keys, THIS_MACHINE, THIS_MACHINE_TITLE } from '../lib/platform';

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
      return IS_WINDOWS ? 'pc · android · ios · agents' : 'mac · android · ios · agents';
    default: {
      const text = filter.text.trim();
      return [text && `"${text}"`, filter.tags.length ? filter.tags.join(' ') : 'all tags', filter.levels.length ? filter.levels.join(' ') : null, filter.showRequests ? 'lines and flows' : 'lines only'].filter(Boolean).join(' · ');
    }
  }
}

/**
 * The proxy's address with its state. Two targets: the IP alone, or the whole address when the port is clicked.
 * The IP is the best one for a device; when this Mac is on more networks (a VPN beside the Wi-Fi), "+1" lists them all.
 */
function Address({ withState }: { withState: boolean }) {
  const status = useApp((s) => s.status);
  const isMock = useApp((s) => s.isMock);
  const showToast = useUi((s) => s.showToast);
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  const closeMenu = useCallback(() => setMenuAt(null), []);
  const capturing = status?.capturing ?? false;
  const networks = status?.networks ?? [];
  const ip = status?.addresses[0] ?? '127.0.0.1';
  const address = status ? `${ip}:${status.port}` : '';
  const shown = networks.find((network) => network.ip === ip);

  const copy = (text: string) => {
    void navigator.clipboard.writeText(text).then(
      () => showToast(`Copied ${text}`),
      () => showToast('Could not copy to the clipboard'),
    );
  };

  const items: MenuItem[] = status
    ? [
        ...networks.map((network) => ({ label: `${network.ip}:${status.port}`, hint: networkName(network), onSelect: () => copy(`${network.ip}:${status.port}`) })),
        'separator' as const,
        { label: `127.0.0.1:${status.port}`, hint: THIS_MACHINE, onSelect: () => copy(`127.0.0.1:${status.port}`) },
      ]
    : [];

  const toggleMenu = (e: React.MouseEvent<HTMLButtonElement>) => {
    if (menuAt) return setMenuAt(null);
    // Networks come and go (a VPN switched on): look again before listing them.
    void useApp.getState().refreshStatus();
    const rect = e.currentTarget.getBoundingClientRect();
    setMenuAt({ x: rect.left, y: rect.bottom + 4 });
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
              <button
                type="button"
                className="rounded-[3px] hover:bg-tint"
                title={shown ? `Copy ${ip} (${networkName(shown)}, ${shown.interface})` : `Copy ${ip}`}
                aria-label={`Copy the IP address ${ip}`}
                onClick={() => copy(ip)}
              >
                {ip}
              </button>
              :
              <button type="button" className="rounded-[3px] hover:bg-tint" title={`Copy ${address}`} aria-label={`Copy the proxy address ${address}`} onClick={() => copy(address)}>
                {status.port}
              </button>
            </span>
          )}
          {status?.running && networks.length > 1 && (
            <button
              type="button"
              className={cx('-ml-1 rounded-[3px] px-1 text-[11px] hover:bg-tint hover:text-fg', menuAt ? 'bg-tint text-fg' : 'text-faint')}
              title={`${THIS_MACHINE_TITLE} is on more networks: list every address`}
              aria-label={`Show all ${networks.length} addresses of ${THIS_MACHINE}`}
              aria-haspopup="menu"
              aria-expanded={menuAt !== null}
              // The open menu closes on any mousedown outside it; this button toggles it instead.
              onMouseDown={(e) => e.stopPropagation()}
              onClick={toggleMenu}
            >
              +{networks.length - 1}
            </button>
          )}
        </>
      )}
      {isMock && <span className="shrink-0 rounded-[3px] border border-warn/45 px-1 text-[10px] text-warn">mock data</span>}
      {menuAt && <ContextMenu menu={{ ...menuAt, items }} onClose={closeMenu} />}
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
    // On a Mac 84px stay empty for the traffic lights, which macOS draws over the bar.
    // Windows draws its own title bar above the window, so the bar starts at the edge.
    <header data-tauri-drag-region className={cx('flex h-[49px] shrink-0 items-center gap-3.5 border-b border-line bg-panel pr-3.5', IS_WINDOWS ? 'pl-3.5' : 'pl-[84px]')}>
      <div data-tauri-drag-region className="flex shrink-0 items-center gap-2">
        <img src={mark} alt="" width={22} height={22} draggable={false} className="pointer-events-none" />
        <span data-tauri-drag-region className="text-[14px] font-semibold tracking-[-0.01em]">
          proxyboy
        </span>
        {/* Only capture has the sources column. */}
        {view === 'capture' && (
          <button
            type="button"
            title={keys(`${sourcesVisible ? 'Hide' : 'Show'} the sources column (⌥⌘S)`)}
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
