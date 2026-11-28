import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ChevronDown, ChevronUp } from 'lucide-react';
import { getBackend } from '../lib/backend';
import { shortType } from '../lib/filters';
import { formatBytes, formatClock, formatDuration, toCurl } from '../lib/format';
import type { FlowDetail, FlowSummary, FlowTag } from '../lib/types';
import { diffFlows, redirectFromFlow, scriptFromFlow, mockFromFlow } from '../features/flowActions';
import { TOOL_OF_TAG } from '../features/tools';
import { useApp } from '../store/app';
import { useFlows } from '../store/flows';
import { useUi } from '../store/ui';
import { ContextMenu, type MenuItem, type MenuState } from './ContextMenu';
import { EmptyState, cx, statusColor } from './ui';
import { readStored, writeStored } from '../lib/storage';

type ColumnKey = 'id' | 'rule' | 'method' | 'status' | 'host' | 'path' | 'client' | 'type' | 'requestSize' | 'responseSize' | 'durationMs' | 'startedAt';

interface Column {
  key: ColumnKey;
  label: string;
  /** The column's name in the menu that shows and hides it; set on the ones that can be hidden. */
  optional?: string;
  align?: 'right';
  /** Starting width in pixels. HOST starts as a share of the free room instead, and PATH always is one. */
  width?: number;
  /** What the column sorts by. */
  value: (flow: FlowSummary) => string | number | null;
}

// In the order they are drawn. HOST and PATH share the room that is left until the user
// gives one of them a width; then it becomes a fixed track and the other keeps flowing.
const COLUMNS: Column[] = [
  { key: 'id', label: '#', width: 40, value: (f) => f.id },
  { key: 'method', label: 'Method', width: 54, value: (f) => f.method },
  { key: 'status', label: 'Code', width: 40, value: (f) => f.status },
  { key: 'host', label: 'Host', value: (f) => f.host },
  { key: 'path', label: 'Path', value: (f) => f.path },
  { key: 'rule', label: 'Rule', width: 72, value: (f) => f.tags.map((tag) => TOOL_OF_TAG[tag]).join(' ') },
  { key: 'client', label: 'Client', optional: 'Client', width: 104, value: (f) => f.client },
  { key: 'type', label: 'Type', width: 48, value: (f) => shortType(f) },
  { key: 'requestSize', label: 'Sent', optional: 'Request size', align: 'right', width: 62, value: (f) => f.requestSize },
  { key: 'responseSize', label: 'Size', align: 'right', width: 62, value: (f) => f.responseSize },
  { key: 'durationMs', label: 'Time', align: 'right', width: 64, value: (f) => f.durationMs },
  { key: 'startedAt', label: 'Started', optional: 'Start time', width: 92, value: (f) => f.startedAt },
];

const ROW_HEIGHT = 26;
const COLUMN_GAP = 8;
const SIDE_PADDING = 14;
// Floors of the two flowing columns. No column is dropped for room, so these are what
// HOST and PATH keep when the table is narrow and scrolls sideways.
const HOST_MIN_WIDTH = 120;
const PATH_MIN_WIDTH = 200;
const MIN_COLUMN_WIDTH = 32;
const MAX_COLUMN_WIDTH = 2000;
const LAYOUT_KEY = 'flowColumns';

/**
 * The colour of each kind of rule that changes a flow: the bar and tint of a row it touched,
 * and its chip. An exposed port only carries the flow, so it has none and marks nothing.
 */
const RULE_COLOR: Partial<Record<FlowTag, string>> = {
  mock: 'var(--color-signal-fg)',
  redirect: 'var(--color-wire)',
  script: 'var(--color-script)',
};
/** The rule a row is marked for: the first that changed the flow. */
const markingTag = (flow: FlowSummary) => flow.tags.find((tag) => RULE_COLOR[tag] !== undefined);

// Cells truncate, so each carries its exact value as a tooltip. The formatters are shared:
// building one per cell is what makes toLocaleString slow in a long table.
const EXACT_NUMBER = new Intl.NumberFormat('en-US');
const FULL_DATE = new Intl.DateTimeFormat(undefined, { weekday: 'short', year: 'numeric', month: 'short', day: 'numeric' });

const exactBytes = (bytes: number) => `${EXACT_NUMBER.format(bytes)} ${bytes === 1 ? 'byte' : 'bytes'}`;
/** A tooltip is left out rather than shown empty. */
const tip = (text: string | null) => text || undefined;

const GRID = 'grid [grid-template-columns:var(--flow-columns)] items-center gap-x-2 px-3.5';

interface Layout {
  /** Widths the user has set; a column without one has its starting width. */
  widths: Partial<Record<ColumnKey, number>>;
  /** The optional columns that are shown. */
  shown: ColumnKey[];
}

function loadLayout(): Layout {
  const layout: Layout = { widths: {}, shown: [] };
  try {
    const stored = JSON.parse(readStored(LAYOUT_KEY) ?? '{}') as { widths?: Record<string, unknown>; shown?: unknown };
    for (const column of COLUMNS) {
      const width = stored.widths?.[column.key];
      if (typeof width === 'number' && Number.isFinite(width)) layout.widths[column.key] = Math.max(MIN_COLUMN_WIDTH, Math.min(MAX_COLUMN_WIDTH, width));
    }
    if (Array.isArray(stored.shown)) layout.shown = COLUMNS.filter((c) => c.optional && (stored.shown as unknown[]).includes(c.key)).map((c) => c.key);
  } catch {
    // Unreadable storage just means the starting layout.
  }
  return layout;
}

/**
 * Which columns are shown and how wide. Header and rows read the track sizes from a CSS
 * variable set on the table, so resizing does not re-render any row. Every chosen column
 * is always there: a table too narrow for them scrolls sideways.
 */
function useColumns() {
  const [layout, setLayout] = useState(loadLayout);

  const save = (next: Layout) => {
    writeStored(LAYOUT_KEY, JSON.stringify(next));
  };

  const widthOf = (column: Column) => layout.widths[column.key] ?? column.width;
  /** The track's floor: a flowing column has no width until it is resized. */
  const floorOf = (column: Column) => widthOf(column) ?? (column.key === 'path' ? PATH_MIN_WIDTH : HOST_MIN_WIDTH);
  const minWidthOf = (columns: Column[]) =>
    columns.reduce((sum, column) => sum + floorOf(column), 0) + COLUMN_GAP * (columns.length - 1) + SIDE_PADDING * 2;

  // Keyed by what is shown, so the rows' columns keep their identity while a width changes.
  const shownKeys = layout.shown.join(' ');
  const visible = useMemo(() => COLUMNS.filter((c) => !c.optional || shownKeys.split(' ').includes(c.key)), [shownKeys]);

  /**
   * Starts dragging a column's right edge. `from` is its width now, measured, because
   * HOST and PATH have none of their own until they are first resized.
   */
  const startResize = (e: React.PointerEvent, key: ColumnKey, from: number) => {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    let latest = layout;
    const onMove = (ev: PointerEvent) => {
      const width = Math.round(Math.max(MIN_COLUMN_WIDTH, Math.min(MAX_COLUMN_WIDTH, from + ev.clientX - startX)));
      latest = { ...latest, widths: { ...latest.widths, [key]: width } };
      setLayout(latest);
    };
    const onUp = () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      document.body.style.cursor = '';
      save(latest);
    };
    document.body.style.cursor = 'col-resize';
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
  };

  const update = (next: Layout) => {
    setLayout(next);
    save(next);
  };
  /** Used by the keyboard: set one column's width from the edge's current position. */
  const resize = (key: ColumnKey, width: number) => {
    const clamped = Math.max(MIN_COLUMN_WIDTH, Math.min(MAX_COLUMN_WIDTH, Math.round(width)));
    update({ ...layout, widths: { ...layout.widths, [key]: clamped } });
  };
  const reset = (key: ColumnKey) => {
    const widths = { ...layout.widths };
    delete widths[key];
    update({ ...layout, widths });
  };
  const toggle = (key: ColumnKey) => update({ ...layout, shown: layout.shown.includes(key) ? layout.shown.filter((k) => k !== key) : [...layout.shown, key] });

  const tracks = visible.map((column) => {
    const width = widthOf(column);
    if (width === undefined) {
      const fraction = column.key === 'path' ? 1.4 : 1;
      return `minmax(${floorOf(column)}px, ${fraction}fr)`;
    }
    return `${width}px`;
  });
  const style = { '--flow-columns': tracks.join(' '), '--flow-min-width': `${minWidthOf(visible)}px` } as React.CSSProperties;

  return { visible, shown: layout.shown, style, startResize, resize, widthOf, reset, toggle };
}

function cell(key: ColumnKey, flow: FlowSummary): ReactNode {
  switch (key) {
    case 'id':
      return <div className="truncate text-faint" title={String(flow.id)}>{flow.id}</div>;
    case 'rule': {
      // The rule the row is marked for comes first, so the chip's name and colour agree.
      const marking = markingTag(flow);
      const tools = [...flow.tags].sort((a, b) => Number(b === marking) - Number(a === marking)).map((tag) => TOOL_OF_TAG[tag]);
      // The chip takes the row's rule colour (--rule, set on the row), not the solid lime of Tag.
      return (
        <div className="flex min-w-0 items-center gap-1" title={tip(tools.join(', '))}>
          {tools.length > 0 && <span className="flow-rule-chip inline-block shrink-0 rounded-[3px] px-1.5 py-px font-mono text-[10px] leading-[14px] font-semibold tracking-[0.03em] whitespace-nowrap">{tools[0]}</span>}
          {tools.length > 1 && <span className="text-[10px] text-faint">+{tools.length - 1}</span>}
        </div>
      );
    }
    case 'method':
      return <div className="truncate" title={tip(flow.method)}>{flow.method}</div>;
    case 'status':
      if (flow.state === 'failed') return <div className="font-semibold text-err" title={tip(flow.error)}>ERR</div>;
      return <div className={statusColor(flow.status)} title={flow.status === null ? undefined : String(flow.status)}>{flow.status ?? '…'}</div>;
    case 'host':
      return <div className="truncate" title={tip(flow.host)}>{flow.host}</div>;
    case 'path': {
      const failed = flow.state === 'failed';
      return (
        <div className={cx('truncate', failed ? 'text-err' : 'text-fg')} title={tip(failed && flow.error ? `${flow.url}\n${flow.error}` : flow.url)}>
          {flow.path}
        </div>
      );
    }
    case 'client':
      return <div className="truncate" title={tip(flow.client)}>{flow.client}</div>;
    case 'type': {
      const type = shortType(flow);
      return <div className="truncate" title={tip(type)}>{type}</div>;
    }
    case 'requestSize':
      return <div className="truncate text-right" title={flow.requestSize ? exactBytes(flow.requestSize) : undefined}>{flow.requestSize ? formatBytes(flow.requestSize) : ''}</div>;
    case 'responseSize':
      return <div className="truncate text-right" title={flow.responseSize === null ? undefined : exactBytes(flow.responseSize)}>{formatBytes(flow.responseSize)}</div>;
    case 'durationMs':
      return <div className="truncate text-right" title={flow.durationMs === null ? undefined : `${EXACT_NUMBER.format(flow.durationMs)} ms`}>{formatDuration(flow.durationMs)}</div>;
    case 'startedAt': {
      const clock = formatClock(flow.startedAt);
      return <div className="truncate" title={`${FULL_DATE.format(flow.startedAt)}, ${clock}`}>{clock}</div>;
    }
  }
}

interface RowProps {
  flow: FlowSummary;
  columns: Column[];
  top: number;
  index: number;
  selected: boolean;
  onMouseDown: (e: React.MouseEvent, flow: FlowSummary) => void;
  onContextMenu: (e: React.MouseEvent, flow: FlowSummary) => void;
}

const FlowRow = memo(function FlowRow({ flow, columns, top, index, selected, onMouseDown, onContextMenu }: RowProps) {
  // A flow a rule changed is marked in the colour of that rule's kind: .flow-ruled
  // (index.css) draws the bar and the tint from --rule, and the Rule chip inherits it.
  const marking = markingTag(flow);
  const rule = marking && RULE_COLOR[marking];
  return (
    <div
      role="row"
      aria-rowindex={index + 1}
      aria-selected={selected}
      onMouseDown={(e) => onMouseDown(e, flow)}
      onContextMenu={(e) => onContextMenu(e, flow)}
      className={cx(GRID, 'absolute right-0 left-0 font-mono text-[12px] text-muted', rule && 'flow-ruled', selected ? 'bg-select' : !rule && 'hover:bg-hover')}
      style={{ height: ROW_HEIGHT, transform: `translateY(${top}px)`, '--rule': rule } as React.CSSProperties}
    >
      {columns.map((column, columnIndex) => (
        <div key={column.key} role="gridcell" aria-colindex={columnIndex + 1} className="min-w-0">
          {cell(column.key, flow)}
        </div>
      ))}
    </div>
  );
});

export function FlowTable({ flows }: { flows: FlowSummary[] }) {
  const selected = useUi((s) => s.selected);
  const focusedId = useUi((s) => s.focusedId);
  const follow = useUi((s) => s.follow);
  const select = useUi((s) => s.select);
  const nothingCaptured = useFlows((s) => s.order.length === 0);
  const status = useApp((s) => s.status);
  const [sort, setSort] = useState<{ key: ColumnKey; dir: 1 | -1 }>({ key: 'id', dir: 1 });
  /** Width of the body's vertical scrollbar, so the header's columns stay over the rows' when it appears. */
  const [scrollbar, setScrollbar] = useState(0);
  const columns = useColumns();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const header = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);

  const rows = useMemo(() => {
    if (sort.key === 'id') return sort.dir === 1 ? flows : [...flows].reverse();
    const { dir } = sort;
    const value = COLUMNS.find((c) => c.key === sort.key)!.value;
    return [...flows].sort((a, b) => {
      const x = value(a);
      const y = value(b);
      if (x === y) return a.id - b.id;
      if (x === null) return 1;
      if (y === null) return -1;
      return (x < y ? -1 : 1) * dir;
    });
  }, [flows, sort]);

  // Handlers read the latest rows through a ref so memoised rows are not re-rendered on every batch.
  const rowsRef = useRef(rows);
  rowsRef.current = rows;

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
  });

  // Follow new traffic: always while follow is on, otherwise only while parked at the bottom.
  const lastId = rows.length ? rows[rows.length - 1].id : null;
  const followsTail = sort.key === 'id' && sort.dir === 1;
  useEffect(() => {
    if (lastId === null || !followsTail) return;
    if (follow) {
      select([lastId], lastId);
      virtualizer.scrollToIndex(rowsRef.current.length - 1, { align: 'end' });
    } else if (atBottom.current) {
      virtualizer.scrollToIndex(rowsRef.current.length - 1, { align: 'end' });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lastId, follow, followsTail]);

  // A flow opened from elsewhere (a rule's last flows, a trace line) is brought into view.
  useEffect(() => {
    if (focusedId === null) return;
    const index = rowsRef.current.findIndex((f) => f.id === focusedId);
    if (index >= 0) virtualizer.scrollToIndex(index);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusedId]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => setScrollbar(el.offsetWidth - el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [rows.length]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < ROW_HEIGHT * 2;
    // The header is a separate element; keep its columns over the body when scrolled sideways.
    if (header.current) header.current.scrollLeft = el.scrollLeft;
  };

  const onRowMouseDown = useCallback(
    (e: React.MouseEvent, flow: FlowSummary) => {
      if (e.button !== 0) return;
      const ui = useUi.getState();
      const list = rowsRef.current;
      if (e.shiftKey && ui.focusedId !== null) {
        const from = list.findIndex((f) => f.id === ui.focusedId);
        const to = list.findIndex((f) => f.id === flow.id);
        if (from >= 0 && to >= 0) {
          const [lo, hi] = from < to ? [from, to] : [to, from];
          select(list.slice(lo, hi + 1).map((f) => f.id), ui.focusedId);
          return;
        }
      }
      if (e.metaKey || e.ctrlKey) {
        const next = new Set(ui.selected);
        if (!next.delete(flow.id)) next.add(flow.id);
        select(next, flow.id);
        return;
      }
      if (ui.follow) ui.setFollow(false);
      select([flow.id], flow.id);
    },
    [select],
  );

  const removeSelected = useCallback(async (ids: number[]) => {
    if (ids.length === 0) return;
    await (await getBackend()).clearFlows(ids);
    useUi.getState().select([], null);
  }, []);

  const onRowContextMenu = useCallback(
    (e: React.MouseEvent, flow: FlowSummary) => {
      e.preventDefault();
      const ui = useUi.getState();
      let ids = [...ui.selected];
      if (!ui.selected.has(flow.id)) {
        ids = [flow.id];
        select(ids, flow.id);
      }
      const copy = (text: string, what: string) => {
        void navigator.clipboard.writeText(text);
        ui.showToast(`${what} copied`);
      };
      const withDetail = async (use: (detail: FlowDetail) => void) => {
        const detail = await (await getBackend()).getFlow(flow.id);
        if (detail) use(detail);
      };
      const pinned = ui.pinnedHosts.has(flow.host);
      // A diff needs exactly two flows, so the entries only appear then.
      const diff: MenuItem[] =
        ids.length === 2
          ? [
              'separator',
              { label: 'Diff answers', onSelect: () => void diffFlows(ids, 'response') },
              { label: 'Diff requests', onSelect: () => void diffFlows(ids, 'request') },
            ]
          : [];
      setMenu({
        x: e.clientX,
        y: e.clientY,
        items: [
          { label: 'Copy URL', onSelect: () => copy(flow.url, 'URL') },
          { label: 'Copy as cURL', onSelect: () => void withDetail((d) => copy(toCurl(d), 'cURL command')) },
          {
            label: 'Copy response body',
            disabled: flow.state !== 'completed',
            onSelect: () => void withDetail((d) => copy(d.responseBody?.text ?? '', 'Response body')),
          },
          ...diff,
          'separator',
          { label: 'Mock this answer…', onSelect: () => void mockFromFlow(flow) },
          { label: 'Redirect this host…', onSelect: () => redirectFromFlow(flow) },
          { label: 'Change with a script…', onSelect: () => scriptFromFlow(flow) },
          'separator',
          { label: pinned ? `Unpin ${flow.host}` : `Pin ${flow.host}`, onSelect: () => ui.togglePinned(flow.host) },
          { label: ids.length > 1 ? `Delete ${ids.length} flows` : 'Delete', danger: true, onSelect: () => void removeSelected(ids) },
        ],
      });
    },
    [removeSelected, select],
  );

  const onKeyDown = (e: React.KeyboardEvent) => {
    const list = rowsRef.current;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (list.length === 0) return;
      const current = list.findIndex((f) => f.id === focusedId);
      const next = Math.max(0, Math.min(list.length - 1, current < 0 ? 0 : current + (e.key === 'ArrowDown' ? 1 : -1)));
      const id = list[next].id;
      if (e.shiftKey) select(new Set(selected).add(id), id);
      else select([id], id);
      virtualizer.scrollToIndex(next);
    } else if (e.key === 'a' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      select(list.map((f) => f.id), focusedId);
    } else if ((e.key === 'Backspace' || e.key === 'Delete') && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      void removeSelected([...selected]);
    } else if (e.key === ' ' && !e.metaKey && !e.ctrlKey && !e.altKey) {
      // Only here, with the table in focus: anywhere else a space is typing.
      e.preventDefault();
      const app = useApp.getState();
      if (app.status) void app.setCapturing(!app.status.capturing);
    }
  };

  const toggleSort = (key: ColumnKey) => setSort((s) => (s.key === key ? { key, dir: s.dir === 1 ? -1 : 1 } : { key, dir: 1 }));

  const openColumnMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    setMenu({
      x: e.clientX,
      y: e.clientY,
      items: COLUMNS.filter((c) => c.optional).map((c) => ({ label: c.optional!, checked: columns.shown.includes(c.key), toggle: true, onSelect: () => columns.toggle(c.key) })),
    });
  };

  const address = status ? `${status.addresses[0] ?? '127.0.0.1'}:${status.port}` : '';

  return (
    <div className="flex h-full min-h-0 flex-col bg-bg" style={columns.style}>
      <div ref={header} className="flex overflow-hidden border-b border-line" onContextMenu={openColumnMenu} title="Right-click to choose the columns">
        <div role="row" className={cx(GRID, 'h-7 min-w-[var(--flow-min-width)] flex-1 font-mono text-[10px] tracking-[0.08em] text-faint uppercase')}>
          {columns.visible.map((col) => {
            const sorted = sort.key === col.key;
            return (
              <div key={col.key} role="columnheader" aria-sort={sorted ? (sort.dir === 1 ? 'ascending' : 'descending') : undefined} className="relative flex h-full min-w-0">
                <button type="button" onClick={() => toggleSort(col.key)} className={cx('flex h-full min-w-0 flex-1 items-center gap-1 tracking-[inherit] uppercase hover:text-fg', col.align === 'right' && 'justify-end', sorted && 'text-muted')}>
                  <span className="truncate">{col.label}</span>
                  {sorted && sort.key !== 'id' && (sort.dir === 1 ? <ChevronUp size={10} className="shrink-0" /> : <ChevronDown size={10} className="shrink-0" />)}
                  {sorted && sort.key === 'id' && sort.dir === -1 && <ChevronDown size={10} className="shrink-0" />}
                </button>
                {/* Report the measured width: a flowing column has none stored. */}
                <span
                  role="separator"
                  aria-orientation="vertical"
                  aria-label={`Resize the ${col.label} column`}
                  aria-valuemin={MIN_COLUMN_WIDTH}
                  aria-valuemax={MAX_COLUMN_WIDTH}
                  ref={(el) => {
                    const width = el?.parentElement?.getBoundingClientRect().width;
                    if (el && width) el.setAttribute('aria-valuenow', String(Math.round(width)));
                  }}
                  title="Drag to resize, double-click to reset"
                  tabIndex={0}
                  onPointerDown={(e) => columns.startResize(e, col.key, e.currentTarget.parentElement!.getBoundingClientRect().width)}
                  onDoubleClick={() => columns.reset(col.key)}
                  onKeyDown={(e) => {
                    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
                    e.preventDefault();
                    const width = e.currentTarget.parentElement!.getBoundingClientRect().width;
                    const step = (e.key === 'ArrowRight' ? 1 : -1) * (e.shiftKey ? 10 : 1);
                    columns.resize(col.key, width + step);
                  }}
                  className="absolute top-0 z-10 h-full w-2 -right-2 cursor-col-resize hover:bg-wire/50 focus-visible:bg-wire/50 focus-visible:outline-none"
                />
              </div>
            );
          })}
        </div>
        {/* Stands over the body's scrollbar. An element rather than padding, so the header
            scrolls exactly as far sideways as the body in every engine. */}
        <div className="shrink-0" style={{ width: scrollbar }} />
      </div>

      <div ref={scroller} role="grid" aria-label="Flows" aria-rowcount={rows.length} aria-colcount={columns.visible.length} aria-multiselectable="true" tabIndex={0} onKeyDown={onKeyDown} onScroll={onScroll} className="min-h-0 flex-1 overflow-auto focus:outline-none focus-visible:shadow-[inset_0_0_0_1px_var(--color-wire)]">
        {rows.length === 0 ? (
          <EmptyState>
            {nothingCaptured ? (
              <div>
                Nothing captured yet. Point a device at <span className="selectable font-mono text-[12px] text-muted">{address}</span>, or type <span className="font-mono text-[12px] text-muted">connect</span>.
              </div>
            ) : (
              'No flow matches. Pick another source, or relax the filters.'
            )}
          </EmptyState>
        ) : (
          <div className="relative min-w-[var(--flow-min-width)]" style={{ height: virtualizer.getTotalSize() }}>
            {virtualizer.getVirtualItems().map((item) => {
              const flow = rows[item.index];
              return <FlowRow key={flow.id} flow={flow} columns={columns.visible} top={item.start} index={item.index} selected={selected.has(flow.id)} onMouseDown={onRowMouseDown} onContextMenu={onRowContextMenu} />;
            })}
          </div>
        )}
      </div>

      {menu && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
    </div>
  );
}
