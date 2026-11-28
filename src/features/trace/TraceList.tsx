import { memo, useCallback, useEffect, useRef, useState } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { ContextMenu, type MenuState } from '../../components/ContextMenu';
import { LEVEL_TEXT, Tag, cx, statusColor } from '../../components/ui';
import { getBackend } from '../../lib/backend';
import { formatClock, formatDuration } from '../../lib/format';
import type { FlowSummary } from '../../lib/types';
import type { TraceRow } from '../../store/derived';
import { useApp } from '../../store/app';
import { useFlows } from '../../store/flows';
import { useUi } from '../../store/ui';
import { TOOL_OF_TAG } from '../tools';
import { localTraceUrl } from './addresses';
import { copyText, lineJson } from './copy';
import { keys, THIS_MACHINE } from '../../lib/platform';

const LINE_HEIGHT = 34;
const FLOW_HEIGHT = 26;
/** The card's padding above the first row and below the last. */
const PAD = 6;
const heightOf = (row: TraceRow) => (row.kind === 'line' ? LINE_HEIGHT : FLOW_HEIGHT);

// #, time, what happened, duration.
const GRID = 'grid grid-cols-[40px_100px_minmax(0,1fr)_auto] items-center gap-x-3 px-3.5';

/** An outlined chip: the tag an app gave its line. */
export function LineTag({ tag }: { tag: string }) {
  return <span className="shrink-0 rounded-[3px] border border-strong px-1.5 font-mono text-[11px] whitespace-nowrap text-muted">{tag}</span>;
}

/** A flow's code as capture shows it: pending is an ellipsis, a failure is ERR with its reason on hover. */
export function FlowCode({ flow, className }: { flow: FlowSummary; className?: string }) {
  if (flow.state === 'failed')
    return (
      <span className={cx('font-semibold text-err', className)} title={flow.error ?? undefined}>
        ERR
      </span>
    );
  return <span className={cx(statusColor(flow.status), className)}>{flow.status ?? '…'}</span>;
}

interface RowProps {
  row: TraceRow;
  top: number;
  selected: boolean;
  onMouseDown: (e: React.MouseEvent, row: TraceRow) => void;
  onDoubleClick: (row: TraceRow) => void;
  onContextMenu: (e: React.MouseEvent, row: TraceRow) => void;
}

const Row = memo(function Row({ row, top, selected, onMouseDown, onDoubleClick, onContextMenu }: RowProps) {
  const line = row.kind === 'line';
  return (
    <div
      role="row"
      aria-selected={selected}
      onMouseDown={(e) => onMouseDown(e, row)}
      onDoubleClick={() => onDoubleClick(row)}
      onContextMenu={(e) => onContextMenu(e, row)}
      className={cx(GRID, 'absolute right-0 left-0', selected ? 'bg-select' : line ? 'bg-stripe hover:bg-hover' : 'hover:bg-hover')}
      style={{ height: heightOf(row), transform: `translateY(${top}px)` }}
    >
      <span role="gridcell" className="truncate text-faint">
        {row.id}
      </span>
      <span role="gridcell" className="truncate text-faint">
        {formatClock(line ? row.line.time : row.flow.startedAt)}
      </span>
      {row.kind === 'line' ? (
        <span role="gridcell" className="flex min-w-0 items-center gap-2.5">
          <span className={cx('w-10 shrink-0 font-semibold', LEVEL_TEXT[row.line.level])}>{row.line.level}</span>
          {row.line.tag !== null && <LineTag tag={row.line.tag} />}
          {/* One line here; the detail beside the list shows the message in full. */}
          <span className="truncate font-sans text-[13px] font-medium text-fg">{row.line.message}</span>
        </span>
      ) : (
        <span role="gridcell" className="flex min-w-0 items-center gap-2.5 pl-[50px] text-muted">
          <span className="min-w-[38px] shrink-0">{row.flow.method}</span>
          <FlowCode flow={row.flow} className="w-7 shrink-0" />
          <span className={cx('truncate', row.flow.state === 'failed' && 'text-err')}>
            {row.flow.host}
            {row.flow.path}
          </span>
          {row.flow.tags.map((tag, index) => (
            <Tag key={index}>{TOOL_OF_TAG[tag]}</Tag>
          ))}
        </span>
      )}
      <span role="gridcell" className="text-right text-faint">
        {line ? '' : formatDuration(row.flow.durationMs)}
      </span>
    </div>
  );
});

/** Trace lines and flows in one list, oldest first, in the order they happened. */
export function TraceList({ rows }: { rows: TraceRow[] }) {
  const selected = useUi((s) => s.selected);
  const focusedId = useUi((s) => s.focusedId);
  const follow = useUi((s) => s.follow);
  const select = useUi((s) => s.select);
  const nothingCaptured = useFlows((s) => s.order.length === 0 && s.traceLines.size === 0);
  const port = useApp((s) => s.status?.port ?? 9090);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);

  // Handlers read the latest rows through a ref so memoised rows are not re-rendered on every batch.
  const rowsRef = useRef(rows);
  rowsRef.current = rows;

  // Rows have two heights. A new key function with each list makes the virtualiser lay
  // the rows out again, since a filter can put any row at any index.
  const getItemKey = useCallback((index: number) => rows[index].id, [rows]);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (index) => heightOf(rowsRef.current[index]),
    getItemKey,
    paddingStart: PAD,
    paddingEnd: PAD,
    overscan: 12,
  });

  // Follow what arrives: always while follow is on, otherwise only while parked at the bottom.
  const lastId = rows.length ? rows[rows.length - 1].id : null;
  useEffect(() => {
    if (lastId === null) return;
    if (follow) select([lastId], lastId);
    if (follow || atBottom.current) virtualizer.scrollToIndex(rowsRef.current.length - 1, { align: 'end' });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lastId, follow]);

  // A row selected from elsewhere (the detail's link, the command bar) is brought into view.
  useEffect(() => {
    if (focusedId === null || useUi.getState().follow) return;
    const index = rowsRef.current.findIndex((r) => r.id === focusedId);
    if (index >= 0) virtualizer.scrollToIndex(index);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusedId]);

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < LINE_HEIGHT * 2;
  };

  const onRowMouseDown = useCallback(
    (e: React.MouseEvent, row: TraceRow) => {
      if (e.button !== 0) return;
      const ui = useUi.getState();
      const list = rowsRef.current;
      if (e.shiftKey && ui.focusedId !== null) {
        const from = list.findIndex((r) => r.id === ui.focusedId);
        const to = list.findIndex((r) => r.id === row.id);
        if (from >= 0 && to >= 0) {
          const [lo, hi] = from < to ? [from, to] : [to, from];
          select(list.slice(lo, hi + 1).map((r) => r.id), ui.focusedId);
          return;
        }
      }
      if (e.metaKey || e.ctrlKey) {
        const next = new Set(ui.selected);
        if (!next.delete(row.id)) next.add(row.id);
        select(next, row.id);
        return;
      }
      if (ui.follow) ui.setFollow(false);
      select([row.id], row.id);
    },
    [select],
  );

  const onRowDoubleClick = useCallback((row: TraceRow) => {
    if (row.kind === 'request') useUi.getState().openFlow(row.id);
  }, []);

  const removeSelected = useCallback(async (ids: number[]) => {
    if (ids.length === 0) return;
    // Flows and trace lines share one id sequence, so one call removes either.
    await (await getBackend()).clearFlows(ids);
    useUi.getState().select([], null);
  }, []);

  const onRowContextMenu = useCallback(
    (e: React.MouseEvent, row: TraceRow) => {
      e.preventDefault();
      const ui = useUi.getState();
      let ids = [...ui.selected];
      if (!ui.selected.has(row.id)) {
        ids = [row.id];
        select(ids, row.id);
      }
      const own =
        row.kind === 'line'
          ? [
              { label: 'Copy message', onSelect: () => copyText(row.line.message, 'Message') },
              { label: 'Copy as JSON', onSelect: () => copyText(lineJson(row.line), 'Trace line') },
            ]
          : [
              { label: 'Copy URL', onSelect: () => copyText(row.flow.url, 'URL') },
              { label: 'Open in capture', hint: '↩', onSelect: () => ui.openFlow(row.id) },
            ];
      setMenu({
        x: e.clientX,
        y: e.clientY,
        items: [...own, 'separator', { label: ids.length > 1 ? `Delete ${ids.length} rows` : 'Delete', hint: keys('⌫'), danger: true, onSelect: () => void removeSelected(ids) }],
      });
    },
    [removeSelected, select],
  );

  const onKeyDown = (e: React.KeyboardEvent) => {
    const list = rowsRef.current;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (list.length === 0) return;
      const current = list.findIndex((r) => r.id === focusedId);
      const next = Math.max(0, Math.min(list.length - 1, current < 0 ? 0 : current + (e.key === 'ArrowDown' ? 1 : -1)));
      const id = list[next].id;
      if (useUi.getState().follow) useUi.getState().setFollow(false);
      if (e.shiftKey) select(new Set(selected).add(id), id);
      else select([id], id);
      virtualizer.scrollToIndex(next);
    } else if (e.key === 'a' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      select(list.map((r) => r.id), focusedId);
    } else if ((e.key === 'Backspace' || e.key === 'Delete') && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      void removeSelected([...selected]);
    } else if (e.key === 'Enter' && focusedId !== null && useFlows.getState().byId.has(focusedId)) {
      e.preventDefault();
      useUi.getState().openFlow(focusedId);
    }
  };

  return (
    <div className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden rounded-lg border border-line bg-panel">
      <div
        ref={scroller}
        role="grid"
        aria-label="Trace lines and flows"
        aria-rowcount={rows.length}
        aria-multiselectable="true"
        tabIndex={0}
        onKeyDown={onKeyDown}
        onScroll={onScroll}
        className="min-h-0 flex-1 overflow-auto rounded-lg focus:outline-none focus-visible:shadow-[inset_0_0_0_1px_var(--color-wire)]"
      >
        {rows.length === 0 ? (
          <div className="flex h-full items-center justify-center p-6 text-center text-[13px] text-faint">
            {nothingCaptured ? (
              <div className="flex max-w-[460px] flex-col items-center gap-3">
                <div>Nothing captured yet. Flows appear here as they are captured, with the lines your app sends between them. Try one from {THIS_MACHINE}:</div>
                <code className="selectable rounded-[5px] border border-line bg-bg px-2.5 py-1.5 font-mono text-[12px] text-fg">curl -d 'checkout started' {localTraceUrl(port)}</code>
              </div>
            ) : (
              'Nothing matches. Choose other levels or tags, or change the text.'
            )}
          </div>
        ) : (
          <div className="relative min-w-[520px] font-mono text-[12px]" style={{ height: virtualizer.getTotalSize() }}>
            {virtualizer.getVirtualItems().map((item) => {
              const row = rows[item.index];
              return <Row key={row.id} row={row} top={item.start} selected={selected.has(row.id)} onMouseDown={onRowMouseDown} onDoubleClick={onRowDoubleClick} onContextMenu={onRowContextMenu} />;
            })}
          </div>
        )}
      </div>
      {menu && <ContextMenu menu={menu} onClose={() => setMenu(null)} />}
    </div>
  );
}
