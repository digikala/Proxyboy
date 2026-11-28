import { useEffect, useMemo, type ReactNode } from 'react';
import type { Header } from '../lib/types';
import { EmptyState } from './ui';

/** Number of case-insensitive occurrences of `needle` (already lower-case) in `text`. */
function countMatches(text: string, needle: string): number {
  const haystack = text.toLowerCase();
  let count = 0;
  for (let at = haystack.indexOf(needle); at !== -1; at = haystack.indexOf(needle, at + needle.length)) count++;
  return count;
}

/** Renders `text` with every occurrence of `needle` (already lower-case) marked. */
function highlight(text: string, needle: string): ReactNode {
  if (!needle) return text;
  const haystack = text.toLowerCase();
  // Lower-casing can change the length of a few characters; skip marking rather than mark the wrong spot.
  if (haystack.length !== text.length) return text;
  const parts: ReactNode[] = [];
  let from = 0;
  for (let at = haystack.indexOf(needle); at !== -1; at = haystack.indexOf(needle, at + needle.length)) {
    if (at > from) parts.push(text.slice(from, at));
    parts.push(
      <mark key={at} className="rounded-xs bg-mark text-on-mark">
        {text.slice(at, at + needle.length)}
      </mark>,
    );
    from = at + needle.length;
  }
  if (from === 0) return text;
  parts.push(text.slice(from));
  return parts;
}

interface KeyValueTableProps {
  rows: Header[];
  empty?: string;
  /** When set, only rows containing the text are shown and the matches are marked. */
  find?: string;
  /** Reports the number of matches for the current `find` text. */
  onFindCount?: (count: number) => void;
}

export function KeyValueTable({ rows, empty = 'Nothing to show', find = '', onFindCount }: KeyValueTableProps) {
  const needle = find.trim().toLowerCase();
  const { visible, count } = useMemo(() => {
    if (!needle) return { visible: rows, count: 0 };
    let total = 0;
    const kept = rows.filter((row) => {
      const hits = countMatches(row.name, needle) + countMatches(row.value, needle);
      total += hits;
      return hits > 0;
    });
    return { visible: kept, count: total };
  }, [rows, needle]);

  useEffect(() => {
    onFindCount?.(count);
    // The callback's identity is not a reason to report again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [count, needle]);

  if (rows.length === 0) return <EmptyState>{empty}</EmptyState>;
  if (visible.length === 0) return <EmptyState>No row contains “{find.trim()}”</EmptyState>;
  return (
    <div className="h-full overflow-auto">
      <table className="w-full table-fixed border-collapse font-mono text-[12px]">
        <thead className="sticky top-0 bg-panel text-[10px] tracking-[0.08em] text-faint uppercase">
          <tr>
            <th className="w-[34%] border-b border-line py-1.5 pr-2 pl-4 text-left font-normal">Key</th>
            <th className="border-b border-line py-1.5 pr-4 pl-2 text-left font-normal">Value</th>
          </tr>
        </thead>
        <tbody className="selectable">
          {visible.map((row, index) => (
            <tr key={index} className="border-b border-line/60 align-top">
              <td className="py-1.5 pr-2 pl-4 break-words text-muted">{highlight(row.name, needle)}</td>
              <td className="py-1.5 pr-4 pl-2 break-all whitespace-pre-wrap">{highlight(row.value, needle)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
