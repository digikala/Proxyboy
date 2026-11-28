import { useMemo, useRef, useState, type ReactNode } from 'react';
import { ArrowDownUp, ChevronDown, ChevronRight } from 'lucide-react';
import { getBackend } from '../lib/backend';
import { EMPTY_SCOPE, type Scope } from '../lib/filters';
import { movePinned, orderPinned, type PinnedSort } from '../lib/pins';
import { useApp } from '../store/app';
import { useSourcesTree, type ClientNode, type HostNode } from '../store/derived';
import { useDevices } from '../store/devices';
import { useFlows } from '../store/flows';
import { useUi } from '../store/ui';
import { ContextMenu, type MenuState } from './ContextMenu';
import { Caption, cx } from './ui';
import { THIS_MACHINE } from '../lib/platform';

const PINNED_SORT_LABELS: [PinnedSort, string][] = [
  ['name', 'Sort by name'],
  ['requests', 'Most flows first'],
  ['recent', 'Recently pinned first'],
  ['manual', 'Manual order'],
];

/** How far the pointer has to travel before a press on a pinned host becomes a drag. */
const DRAG_THRESHOLD_PX = 4;

function sameScope(a: Scope, b: Scope): boolean {
  return a.client === b.client && a.host === b.host && a.pinnedOnly === b.pinnedOnly;
}

/** A phone or another machine is listed by its address; a program on this Mac by its name. */
function isDevice(client: string): boolean {
  return /^\d{1,3}(\.\d{1,3}){3}$/.test(client) || client.includes(':');
}

interface RowProps {
  label: string;
  /** Shown after the label in a quieter colour, such as the name of a paired device. */
  detail?: string;
  count?: number;
  active: boolean;
  onOpen: () => void;
  /** A host listed under the app or device that called it. */
  nested?: boolean;
  /** Set on a row that has hosts under it. */
  expanded?: boolean;
  onToggle?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onPointerDown?: (e: React.PointerEvent) => void;
  /** The row is being dragged to another place. */
  dragging?: boolean;
  /** Draws the line that shows where the dragged row will land: above or below this one. */
  dropEdge?: 'top' | 'bottom';
}

function Row({ label, detail, count, active, onOpen, nested, expanded, onToggle, onContextMenu, onPointerDown, dragging, dropEdge }: RowProps) {
  return (
    <div
      data-row
      onContextMenu={onContextMenu}
      onPointerDown={onPointerDown}
      className={cx('relative mx-1.5 flex h-[26px] items-center rounded-[5px] font-mono text-[12px]', active ? 'bg-select font-semibold text-fg' : 'text-muted hover:bg-hover', dragging && 'opacity-50')}
    >
      {dropEdge && <span className={cx('pointer-events-none absolute inset-x-0 h-0.5 rounded-full bg-wire', dropEdge === 'top' ? '-top-px' : '-bottom-px')} />}
      {onToggle && (
        // In the row's left padding, so the labels of all rows stay in one line.
        <button type="button" aria-expanded={expanded} aria-label={`${expanded ? 'Hide' : 'Show'} the hosts of ${label}`} onClick={onToggle} className="absolute inset-y-0 -left-1.5 flex w-3 items-center justify-center text-faint hover:text-fg">
          {expanded ? <ChevronDown size={9} /> : <ChevronRight size={9} />}
        </button>
      )}
      <button type="button" aria-current={active || undefined} onClick={onOpen} title={detail ? `${label} · ${detail}` : label} className={cx('flex h-full min-w-0 flex-1 items-center gap-1.5 pr-2 text-left', nested ? 'pl-5' : 'pl-2')}>
        <span className="min-w-0 flex-1 truncate">
          {label}
          {detail && <span className="font-normal text-faint"> · {detail}</span>}
        </span>
        {count !== undefined && <span className="shrink-0 font-normal text-faint">{count}</span>}
      </button>
    </div>
  );
}

/** A caption that folds its section away. `actions` sit at its right. */
function Section({ title, open, onToggle, actions, children }: { title: string; open: boolean; onToggle: () => void; actions?: ReactNode; children: ReactNode }) {
  return (
    <section>
      <div className="flex items-center gap-1 pt-3 pr-2.5 pb-1 pl-3.5">
        <button type="button" aria-expanded={open} onClick={onToggle} className="group flex min-w-0 flex-1 items-center gap-1 text-left">
          <Caption className="truncate group-hover:text-fg">{title}</Caption>
          {!open && <ChevronRight size={9} className="shrink-0 text-faint" />}
        </button>
        {actions}
      </div>
      {open && children}
    </section>
  );
}

export function Sources() {
  const tree = useSourcesTree();
  // A paired device's flows are grouped under its address; its name says whose it is.
  const devices = useDevices((s) => s.list?.devices);
  const deviceNames = useMemo(() => new Map((devices ?? []).filter((d) => d.name).map((d) => [d.ip, d.name])), [devices]);
  const lineCount = useFlows((s) => s.traceLines.size);
  const view = useUi((s) => s.view);
  const setView = useUi((s) => s.setView);
  const scope = useUi((s) => s.filter.scope);
  const setScope = useUi((s) => s.setScope);
  const pinnedHosts = useUi((s) => s.pinnedHosts);
  const togglePinned = useUi((s) => s.togglePinned);
  const pinnedSort = useUi((s) => s.pinnedSort);
  const setPinnedSort = useUi((s) => s.setPinnedSort);
  const pinnedOrder = useUi((s) => s.pinnedOrder);
  const arrangePinned = useUi((s) => s.arrangePinned);
  const showToast = useUi((s) => s.showToast);
  /** Sections that are folded away, and the apps and devices whose hosts are shown. */
  const [folded, setFolded] = useState<ReadonlySet<string>>(new Set());
  const [query, setQuery] = useState('');
  const [menu, setMenu] = useState<MenuState | null>(null);
  /** The pinned host being dragged, and the place among the shown hosts it would land in. */
  const [drag, setDrag] = useState<{ host: string; index: number } | null>(null);
  const pinnedList = useRef<HTMLDivElement>(null);
  /** Set at the end of a drag: the click that follows the release must not select the row. */
  const dragJustEnded = useRef(false);

  const toggle = (key: string) => {
    const next = new Set(folded);
    if (!next.delete(key)) next.add(key);
    setFolded(next);
  };
  const sectionOpen = (key: string) => !folded.has(key);
  // The other way round for apps and devices: their hosts stay folded until asked for.
  const clientOpen = (client: string) => folded.has(`client:${client}`);

  const needle = query.trim().toLowerCase();
  const visible = (hosts: HostNode[]) => (needle ? hosts.filter((h) => h.host.toLowerCase().includes(needle)) : hosts);
  const inCapture = view === 'capture';
  const isActive = (other: Scope) => inCapture && sameScope(scope, other);

  const hostMenu = (host: string) => (e: React.MouseEvent) => {
    e.preventDefault();
    setMenu({
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: pinnedHosts.has(host) ? 'Unpin' : 'Pin', onSelect: () => togglePinned(host) },
        { label: 'Copy host', onSelect: () => void navigator.clipboard.writeText(host) },
        'separator',
        {
          label: 'Skip this host',
          onSelect: async () => {
            const { settings, saveSettings } = useApp.getState();
            const name = host.replace(/:\d+$/, '');
            if (!settings || settings.sslExclude.includes(name)) return;
            await saveSettings({ ...settings, sslExclude: [...settings.sslExclude, name] });
            showToast(`${name} is skipped: left encrypted from now on`);
          },
        },
        {
          label: 'Clear flows of this host',
          danger: true,
          onSelect: async () => {
            const ids = [...useFlows.getState().byId.values()].filter((f) => f.host === host).map((f) => f.id);
            await (await getBackend()).clearFlows(ids);
          },
        },
      ],
    });
  };

  const counts = new Map(tree.hosts.map((h) => [h.host, h.count]));
  // Every pinned host in order; only those with traffic have a row.
  const allPinned = orderPinned(pinnedHosts, counts, pinnedSort, pinnedOrder);
  const pinned: HostNode[] = allPinned.filter((host) => counts.has(host)).map((host) => ({ host, count: counts.get(host)! }));
  const shownPinned = visible(pinned);

  /** Starts watching a press on a pinned host; it becomes a drag once the pointer has moved. */
  const startDrag = (host: string) => (e: React.PointerEvent) => {
    if (e.button !== 0 || shownPinned.length < 2) return;
    const startY = e.clientY;
    const shown = shownPinned.map((h) => h.host);
    let index: number | null = null;

    const onMove = (ev: PointerEvent) => {
      if (index === null && Math.abs(ev.clientY - startY) < DRAG_THRESHOLD_PX) return;
      if (index === null) document.body.style.cursor = 'grabbing';
      // The host lands before the first row whose middle is below the pointer.
      const rows = [...(pinnedList.current?.querySelectorAll('[data-row]') ?? [])];
      const above = rows.filter((row) => {
        const box = row.getBoundingClientRect();
        return ev.clientY > box.top + box.height / 2;
      }).length;
      index = Math.min(above, shown.length);
      setDrag({ host, index });
    };
    /** Ends the watch. `released` is false when Escape gave the drag up with the button still down. */
    const stop = (released: boolean) => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onCancel);
      window.removeEventListener('keydown', onKey, true);
      document.body.style.cursor = '';
      setDrag(null);
      if (index === null) return;
      // The click arrives right after the release; the flag has to outlive it and no longer.
      dragJustEnded.current = true;
      const clear = () => setTimeout(() => (dragJustEnded.current = false));
      if (released) clear();
      else window.addEventListener('pointerup', clear, { once: true });
    };
    const onUp = () => {
      const order = index === null ? null : movePinned(allPinned, shown, host, index);
      stop(true);
      if (order) arrangePinned(order);
    };
    const onCancel = () => stop(true);
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== 'Escape') return;
      // The drag is given up; the view stays.
      ev.stopPropagation();
      stop(false);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
    window.addEventListener('keydown', onKey, true);
  };

  /** Where the line goes for the row at `position`; none while the drag would change nothing. */
  const dropEdge = (position: number): 'top' | 'bottom' | undefined => {
    if (!drag) return undefined;
    const from = shownPinned.findIndex((h) => h.host === drag.host);
    if (drag.index === from || drag.index === from + 1) return undefined;
    if (drag.index === position) return 'top';
    return drag.index === shownPinned.length && position === shownPinned.length - 1 ? 'bottom' : undefined;
  };

  const openSortMenu = (x: number, y: number) =>
    setMenu({
      x,
      y,
      items: PINNED_SORT_LABELS.map(([sort, label]) => ({ label, checked: sort === pinnedSort, onSelect: () => setPinnedSort(sort) })),
    });

  /** An app or a device, with the hosts it called under it once unfolded or while the filter finds one. */
  const clientRows = (clients: ClientNode[]) =>
    clients.map((c) => {
      const hosts = visible(c.hosts);
      if (needle && hosts.length === 0) return null;
      const open = clientOpen(c.client) || needle !== '';
      const own: Scope = { client: c.client, host: null, pinnedOnly: false };
      return (
        <div key={c.client}>
          <Row label={c.client} detail={deviceNames.get(c.client)} count={c.count} active={isActive(own)} onOpen={() => setScope(own)} expanded={open} onToggle={() => toggle(`client:${c.client}`)} />
          {open &&
            hosts.map((h) => {
              const under: Scope = { client: c.client, host: h.host, pinnedOnly: false };
              return <Row key={h.host} nested label={h.host} count={h.count} active={isActive(under)} onOpen={() => setScope(under)} onContextMenu={hostMenu(h.host)} />;
            })}
        </div>
      );
    });

  const apps = tree.clients.filter((c) => !isDevice(c.client));
  const phones = tree.clients.filter((c) => isDevice(c.client));
  const everyPinned: Scope = { client: null, host: null, pinnedOnly: true };
  const hosts = visible(tree.hosts);

  return (
    <nav aria-label="Sources" className="flex h-full flex-col bg-sidebar">
      <div className="min-h-0 flex-1 overflow-y-auto py-2">
        <Row label="All flows" count={tree.total} active={isActive(EMPTY_SCOPE)} onOpen={() => setScope(EMPTY_SCOPE)} />
        <Row label="Trace" count={lineCount} active={view === 'trace'} onOpen={() => setView('trace')} />

        {pinned.length > 0 && (
          <Section
            title="Pinned"
            open={sectionOpen('pinned')}
            onToggle={() => toggle('pinned')}
            actions={
              <>
                <button
                  type="button"
                  aria-pressed={isActive(everyPinned)}
                  title="Show the flows of every pinned host"
                  onClick={() => setScope(everyPinned)}
                  className={cx('rounded-[3px] px-1 font-mono text-[10px]', isActive(everyPinned) ? 'bg-select font-semibold text-fg' : 'text-faint hover:text-fg')}
                >
                  all
                </button>
                {pinned.length > 1 && (
                  <button
                    type="button"
                    title="Sort pinned hosts"
                    aria-label="Sort pinned hosts"
                    onClick={(e) => {
                      const box = e.currentTarget.getBoundingClientRect();
                      openSortMenu(box.left, box.bottom + 4);
                    }}
                    className="flex h-4 w-4 items-center justify-center rounded-[3px] text-faint hover:text-fg"
                  >
                    <ArrowDownUp size={10} />
                  </button>
                )}
              </>
            }
          >
            <div
              ref={pinnedList}
              onClickCapture={(e) => {
                if (!dragJustEnded.current) return;
                dragJustEnded.current = false;
                e.stopPropagation();
              }}
            >
              {shownPinned.map((h, position) => {
                const own: Scope = { client: null, host: h.host, pinnedOnly: false };
                return (
                  <Row
                    key={h.host}
                    label={h.host}
                    count={h.count}
                    // The same host is listed again under Hosts; one selection, shown once.
                    active={isActive(own)}
                    onOpen={() => setScope(own)}
                    onContextMenu={hostMenu(h.host)}
                    onPointerDown={startDrag(h.host)}
                    dragging={drag?.host === h.host}
                    dropEdge={dropEdge(position)}
                  />
                );
              })}
            </div>
          </Section>
        )}

        {apps.length > 0 && (
          <Section title={`Apps on ${THIS_MACHINE}`} open={sectionOpen('apps')} onToggle={() => toggle('apps')}>
            {clientRows(apps)}
          </Section>
        )}

        {phones.length > 0 && (
          <Section title="Devices" open={sectionOpen('devices')} onToggle={() => toggle('devices')}>
            {clientRows(phones)}
          </Section>
        )}

        {tree.hosts.length > 0 && (
          <Section title="Hosts" open={sectionOpen('hosts')} onToggle={() => toggle('hosts')}>
            {hosts.map((h) => {
              const own: Scope = { client: null, host: h.host, pinnedOnly: false };
              // A pinned host shows its selection in the Pinned list above.
              return <Row key={h.host} label={h.host} count={h.count} active={isActive(own) && !shownPinned.some((p) => p.host === h.host)} onOpen={() => setScope(own)} onContextMenu={hostMenu(h.host)} />;
            })}
            {needle && hosts.length === 0 && <div className="px-3.5 py-1 font-mono text-[11px] text-faint">no host contains “{query.trim()}”</div>}
          </Section>
        )}
      </div>

      <div className="shrink-0 border-t border-line p-2">
        <input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== 'Escape' || !query) return;
            e.stopPropagation();
            setQuery('');
          }}
          placeholder="Filter hosts"
          aria-label="Filter hosts"
          spellCheck={false}
          autoComplete="off"
          className="h-[26px] w-full rounded-[5px] border border-strong bg-field px-2 font-mono text-[11px] text-fg placeholder:text-faint focus:border-wire focus:outline-none"
        />
      </div>

      {menu && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
    </nav>
  );
}
