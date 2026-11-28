import { memo, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import { cx } from '../../components/ui';
import { changedSpan, type DiffRow, type JsonDiff, type Line } from '../../lib/jsonDiff';
import { buildItems } from './diffParts';

/** A row's least height; a long value wraps and makes its row taller. */
const ROW_HEIGHT = 25;
/** The column captions above the rows, inside the same scroller (h-8). */
const HEADER_HEIGHT = 32;

const GRID = 'grid grid-cols-[34px_minmax(0,1fr)_30px_minmax(0,1fr)]';
const GLYPH: Record<DiffRow['kind'], string> = { same: '', added: '+', removed: '−', changed: '~' };
const GLYPH_TEXT: Record<DiffRow['kind'], string> = { same: '', added: 'text-fg', removed: 'text-err', changed: 'text-wire' };

/** Where a row sits in the outlined current difference. */
type Ring = 'none' | 'top' | 'middle' | 'bottom' | 'whole';

/** The outline is drawn as inset shadows so that a difference of several rows gets one box around all of them. */
function ringStyle(ring: Ring): CSSProperties | undefined {
  if (ring === 'none') return undefined;
  const line = 'var(--color-wire)';
  const parts = [`inset 1px 0 0 ${line}`, `inset -1px 0 0 ${line}`];
  if (ring === 'top' || ring === 'whole') parts.push(`inset 0 1px 0 ${line}`);
  if (ring === 'bottom' || ring === 'whole') parts.push(`inset 0 -1px 0 ${line}`);
  return { boxShadow: parts.join(', ') };
}

function LineText({ line, span }: { line: Line; span: { start: number; end: number } | null }) {
  const { token } = line;
  let value: ReactNode;
  if (token.kind !== 'scalar') {
    value = token.bracket;
  } else {
    const text = JSON.stringify(token.value);
    if (span) {
      const end = text.length - span.end;
      value = (
        <>
          {text.slice(0, span.start)}
          <span className="rounded-sm bg-wire/25">{text.slice(span.start, end)}</span>
          {text.slice(end)}
        </>
      );
    } else {
      value = text;
    }
  }
  return (
    // Padding rather than spaces, so a wrapped long value stays indented.
    <div className="py-1 pr-2.5 whitespace-pre-wrap [overflow-wrap:anywhere]" style={{ paddingLeft: `calc(10px + ${line.indent * 2}ch)` }}>
      {line.key !== null && `${JSON.stringify(line.key)}: `}
      {value}
      {line.comma && ','}
    </div>
  );
}

/** One half of a row. `side` says which; the colours follow from the row's kind. */
function Half({ row, side, span }: { row: DiffRow; side: 'left' | 'right'; span: { start: number; end: number } | null }) {
  const line = side === 'left' ? row.left : row.right;
  const { kind } = row;
  let look: string;
  if (!line) look = 'bg-bg';
  else if (kind === 'removed') look = 'bg-err-bg text-err line-through';
  else if (kind === 'added') look = 'bg-fg/12 font-semibold text-fg';
  else if (kind === 'changed') look = cx('bg-wire-bg text-fg', side === 'right' && 'font-semibold');
  else look = 'text-muted';
  return <div className={cx('min-w-0', look)}>{line && <LineText line={line} span={span} />}</div>;
}

const RowView = memo(function RowView({ row, index, ring, onPick }: { row: DiffRow; index: number; ring: Ring; onPick: (diff: number) => void }) {
  const { kind, left, right } = row;
  // A scalar that changed: mark the characters that differ.
  let span = null;
  if (kind === 'changed' && left?.token.kind === 'scalar' && right?.token.kind === 'scalar' && left.key === right.key) {
    const found = changedSpan(JSON.stringify(left.token.value), JSON.stringify(right.token.value));
    if (found.start + found.end > 0) span = found;
  }
  return (
    <div
      title={row.path}
      aria-current={ring !== 'none' || undefined}
      onClick={row.diff >= 0 ? () => onPick(row.diff) : undefined}
      className={cx(GRID, 'min-h-[25px] leading-[17px]', row.diff >= 0 && 'cursor-pointer')}
      style={ringStyle(ring)}
    >
      <span className="py-1 pr-2.5 text-right text-faint select-none">{index + 1}</span>
      <Half row={row} side="left" span={span} />
      <span className={cx('py-1 text-center font-semibold select-none', GLYPH_TEXT[kind])} aria-label={kind === 'same' ? undefined : kind}>
        {GLYPH[kind]}
      </span>
      <Half row={row} side="right" span={span} />
    </div>
  );
});

export function DiffList({
  diff,
  showUnchanged,
  current,
  onPick,
  scrollTo,
  header,
}: {
  diff: JsonDiff;
  showUnchanged: boolean;
  current: number;
  onPick: (diff: number) => void;
  /** A new object each time, so asking for the same difference again scrolls again. */
  scrollTo: { diff: number } | null;
  /** The column captions, kept in the scroller so they move sideways with the rows. */
  header: ReactNode;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState<ReadonlySet<number>>(new Set());
  // Folds are identified by row position, which means nothing in a new comparison.
  useEffect(() => setExpanded(new Set()), [diff]);
  const items = useMemo(() => buildItems(diff.rows, expanded, showUnchanged), [diff, expanded, showUnchanged]);
  const itemOfRow = useMemo(() => {
    const map = new Map<number, number>();
    items.forEach((item, index) => item.kind === 'row' && map.set(item.row, index));
    return map;
  }, [items]);

  const virtualizer = useVirtualizer({
    count: items.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 20,
    scrollMargin: HEADER_HEIGHT,
    getItemKey: (index) => {
      const item = items[index];
      return item.kind === 'row' ? item.row : `fold-${item.from}`;
    },
  });

  useEffect(() => {
    if (!scrollTo) return;
    const index = itemOfRow.get(diff.differences[scrollTo.diff]?.row ?? -1);
    if (index !== undefined) virtualizer.scrollToIndex(index, { align: 'center' });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scrollTo]);

  const diffAt = (index: number) => {
    const item = items[index];
    return item?.kind === 'row' ? diff.rows[item.row].diff : -2;
  };
  const ringOf = (index: number): Ring => {
    if (current < 0 || diffAt(index) !== current) return 'none';
    const first = diffAt(index - 1) !== current;
    const last = diffAt(index + 1) !== current;
    return first && last ? 'whole' : first ? 'top' : last ? 'bottom' : 'middle';
  };

  return (
    <div ref={scroller} className="selectable min-h-0 overflow-auto font-mono text-[12px]">
      {header}
      <div className="relative min-w-[720px]" style={{ height: virtualizer.getTotalSize() }}>
        {virtualizer.getVirtualItems().map((virtual) => {
          const item = items[virtual.index];
          return (
            <div
              key={virtual.key}
              ref={virtualizer.measureElement}
              data-index={virtual.index}
              className="absolute right-0 left-0"
              style={{ transform: `translateY(${virtual.start - HEADER_HEIGHT}px)` }}
            >
              {item.kind === 'row' ? (
                <RowView row={diff.rows[item.row]} index={item.row} ring={ringOf(virtual.index)} onPick={onPick} />
              ) : (
                <button
                  type="button"
                  onClick={() => setExpanded(new Set(expanded).add(item.from))}
                  className="block h-[25px] w-full bg-stripe text-center font-sans text-[12px] text-faint select-none hover:text-wire"
                >
                  ⋯ Show {item.to - item.from} unchanged lines
                </button>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
