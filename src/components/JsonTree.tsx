import { useMemo, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { EmptyState } from './ui';

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

// Large arrays render in pages so a 10k-item response does not freeze the view.
const PAGE = 100;

function Leaf({ value }: { value: Json }) {
  if (typeof value === 'string') return <span className="break-all text-fg">"{value}"</span>;
  // null, booleans and numbers
  return <span className="text-wire">{String(value)}</span>;
}

function Node({ name, value, depth }: { name: string | null; value: Json; depth: number }) {
  const isContainer = value !== null && typeof value === 'object';
  const [open, setOpen] = useState(depth < 2);
  const [limit, setLimit] = useState(PAGE);

  const label = name !== null && <span className="text-muted">{name}: </span>;

  if (!isContainer) {
    return (
      <div className="flex" style={{ paddingLeft: depth * 14 + 16 }}>
        <span>
          {label}
          <Leaf value={value} />
        </span>
      </div>
    );
  }

  const entries: [string, Json][] = Array.isArray(value) ? value.map((v, i) => [String(i), v]) : Object.entries(value);
  const summary = Array.isArray(value) ? `[${entries.length}]` : `{${entries.length}}`;

  return (
    <div>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full cursor-pointer items-center text-left hover:bg-hover focus-visible:bg-hover focus-visible:outline-none"
        style={{ paddingLeft: depth * 14 }}
      >
        <span className="flex w-4 shrink-0 justify-center text-faint">{open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}</span>
        <span>
          {label}
          <span className="text-faint">{summary}</span>
        </span>
      </button>
      {open && (
        <>
          {entries.slice(0, limit).map(([key, child]) => (
            <Node key={key} name={key} value={child} depth={depth + 1} />
          ))}
          {entries.length > limit && (
            <button className="text-wire hover:underline" style={{ paddingLeft: (depth + 1) * 14 + 16 }} onClick={() => setLimit(limit + PAGE)}>
              Show {Math.min(PAGE, entries.length - limit)} more of {entries.length - limit}
            </button>
          )}
        </>
      )}
    </div>
  );
}

export function JsonTree({ text }: { text: string }) {
  const parsed = useMemo(() => {
    try {
      return { ok: true as const, value: JSON.parse(text) as Json };
    } catch {
      return { ok: false as const };
    }
  }, [text]);

  if (!parsed.ok) return <EmptyState>The body is not valid JSON.</EmptyState>;
  return (
    <div className="selectable h-full overflow-auto p-2 font-mono text-[12px] leading-[22px]">
      <Node name={null} value={parsed.value} depth={0} />
    </div>
  );
}
