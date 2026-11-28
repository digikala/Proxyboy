import { useCallback, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';
import { cx } from './ui';
import { readStored, writeStored } from '../lib/storage';

interface SplitterProps {
  /** "row" puts panes side by side, "column" stacks them. */
  direction: 'row' | 'column';
  /** Which pane has the fixed size; the other one fills the rest. */
  fixed: 'first' | 'second';
  initial: number;
  min?: number;
  max?: number;
  /** Room always left for the other pane, in a window too small for the remembered size. */
  minOther?: number;
  storageKey: string;
  /** A null pane is put away and the other has the whole room, without being mounted anew: it keeps its scroll position and state. */
  first: ReactNode | null;
  second: ReactNode | null;
}

/** Two panes with a draggable divider; the fixed pane's size is remembered per storageKey. */
export function Splitter({ direction, fixed, initial, min = 120, max = 2000, minOther = 80, storageKey, first, second }: SplitterProps) {
  const [size, setSize] = useState(() => {
    try {
      const stored = Number(readStored(`split.${storageKey}`));
      return stored > 0 ? stored : initial;
    } catch {
      return initial;
    }
  });
  const container = useRef<HTMLDivElement>(null);

  // Always leave room for the flexible pane.
  const clamp = useCallback((value: number, total: number) => Math.max(min, Math.min(value, max, total - minOther)), [max, min, minOther]);

  const onPointerDown = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      const rect = container.current!.getBoundingClientRect();
      const total = direction === 'row' ? rect.width : rect.height;
      let latest = size;
      const onMove = (ev: PointerEvent) => {
        const offset = direction === 'row' ? ev.clientX - rect.left : ev.clientY - rect.top;
        const raw = fixed === 'first' ? offset : total - offset;
        latest = clamp(raw, total);
        setSize(latest);
      };
      const onUp = () => {
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        document.body.style.cursor = '';
        writeStored(`split.${storageKey}`, String(Math.round(latest)));
      };
      document.body.style.cursor = direction === 'row' ? 'col-resize' : 'row-resize';
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
    },
    [clamp, direction, fixed, size, storageKey],
  );

  // The same move without a pointer: arrows nudge the divider, Shift+arrow takes a larger step.
  const onKeyDown = useCallback(
    (e: ReactKeyboardEvent<HTMLDivElement>) => {
      const forward = direction === 'row' ? e.key === 'ArrowRight' : e.key === 'ArrowDown';
      const backward = direction === 'row' ? e.key === 'ArrowLeft' : e.key === 'ArrowUp';
      if (!forward && !backward) return;
      e.preventDefault();
      const rect = container.current?.getBoundingClientRect();
      if (!rect) return;
      const total = direction === 'row' ? rect.width : rect.height;
      const delta = (forward ? 1 : -1) * (e.shiftKey ? 40 : 10);
      const next = clamp(fixed === 'first' ? size + delta : size - delta, total);
      setSize(next);
      writeStored(`split.${storageKey}`, String(Math.round(next)));
    },
    [clamp, direction, fixed, size, storageKey],
  );

  // The size is the user's; the cap only applies while the window is too small for it.
  const cap = `calc(100% - ${minOther}px)`;
  const fixedStyle = direction === 'row' ? { width: size, maxWidth: cap } : { height: size, maxHeight: cap };

  const both = first !== null && second !== null;
  const paneClass = (pane: 'first' | 'second') => cx('min-h-0 min-w-0', both && fixed === pane ? 'shrink-0' : 'flex-1');
  const paneStyle = (pane: 'first' | 'second') => (both && fixed === pane ? fixedStyle : undefined);

  // Each pane keeps its own place among the children, so putting one away does not remount the other.
  return (
    <div ref={container} className={cx('flex h-full min-h-0 w-full min-w-0', direction === 'row' ? 'flex-row' : 'flex-col')}>
      {first !== null && (
        <div key="first" className={paneClass('first')} style={paneStyle('first')}>
          {first}
        </div>
      )}
      {both && (
        <div
          key="separator"
          role="separator"
          aria-orientation={direction === 'row' ? 'vertical' : 'horizontal'}
          aria-label={direction === 'row' ? 'Resize the side-by-side panes' : 'Resize the stacked panes'}
          aria-valuemin={min}
          aria-valuemax={max}
          aria-valuenow={Math.round(size)}
          tabIndex={0}
          onPointerDown={onPointerDown}
          onKeyDown={onKeyDown}
          className={cx(
            'relative z-10 shrink-0 bg-line hover:bg-wire focus-visible:bg-wire focus-visible:outline-none',
            direction === 'row' ? 'w-px cursor-col-resize' : 'h-px cursor-row-resize',
            // Wider invisible hit area so the 1px line is easy to grab.
            direction === 'row' ? 'before:absolute before:inset-y-0 before:-left-1 before:w-[9px]' : 'before:absolute before:inset-x-0 before:-top-1 before:h-[9px]',
          )}
        />
      )}
      {second !== null && (
        <div key="second" className={paneClass('second')} style={paneStyle('second')}>
          {second}
        </div>
      )}
    </div>
  );
}
