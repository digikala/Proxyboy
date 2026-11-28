import { useMemo } from 'react';
import { Search, X } from 'lucide-react';
import { Caption, FilterChip, Kbd, LEVEL_TEXT, cx } from '../../components/ui';
import type { TraceLevel } from '../../lib/types';
import { useFlows } from '../../store/flows';
import { useUi } from '../../store/ui';

const LEVELS: TraceLevel[] = ['debug', 'info', 'warn', 'error'];

/** Every tag the trace lines in memory carry, in the order they first appeared. */
function useSeenTags(): string[] {
  const traceVersion = useFlows((s) => s.traceVersion);
  return useMemo(() => {
    const seen = new Set<string>();
    for (const line of useFlows.getState().traceLines.values()) if (line.tag !== null) seen.add(line.tag);
    return [...seen];
    // `traceVersion` stands in for the mutable store contents.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [traceVersion]);
}

/**
 * A level is shown while its chip is lit. No level chosen means every level, so then all
 * four are lit, as drawn. Each chip switches its own level; switching off the last one
 * lit goes back to all, since a filter that shows no line at all is never what was meant.
 */
function LevelChip({ level, lit, onClick }: { level: TraceLevel; lit: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={lit}
      onClick={onClick}
      title={lit ? `Hide ${level} lines` : `Show ${level} lines`}
      className={cx('h-6 shrink-0 rounded-[4px] border border-strong px-[9px] font-mono text-[11px] whitespace-nowrap', lit ? cx('bg-raised font-semibold hover:bg-raised-hover', LEVEL_TEXT[level]) : 'text-faint hover:text-muted')}
    >
      {level}
    </button>
  );
}

/** LEVEL and TAG chips, then the text filter, which ⌘F and `trace <text>` reach by its id. */
export function TraceFilters() {
  const filter = useUi((s) => s.traceFilter);
  const setFilter = useUi((s) => s.setTraceFilter);
  const seen = useSeenTags();
  // A chosen tag stays on offer after its last line is gone, so it can be switched off.
  const tags = [...seen, ...filter.tags.filter((tag) => !seen.includes(tag))];

  const toggleLevel = (level: TraceLevel) => {
    const lit = filter.levels.length === 0 ? LEVELS : filter.levels;
    const next = lit.includes(level) ? lit.filter((l) => l !== level) : [...lit, level];
    setFilter({ levels: next.length === 0 || next.length === LEVELS.length ? [] : LEVELS.filter((l) => next.includes(l)) });
  };
  const toggleTag = (tag: string) => setFilter({ tags: filter.tags.includes(tag) ? filter.tags.filter((t) => t !== tag) : [...filter.tags, tag] });

  return (
    <div className="flex flex-wrap items-center gap-2">
      <Caption>Level</Caption>
      {LEVELS.map((level) => (
        <LevelChip key={level} level={level} lit={filter.levels.length === 0 || filter.levels.includes(level)} onClick={() => toggleLevel(level)} />
      ))}
      <Caption className="ml-3">Tag</Caption>
      <span className="contents font-mono">
        <FilterChip active={filter.tags.length === 0} onClick={() => setFilter({ tags: [] })} title="Show the lines of every tag">
          all
        </FilterChip>
        {tags.map((tag) => (
          <FilterChip key={tag} active={filter.tags.includes(tag)} onClick={() => toggleTag(tag)}>
            {tag}
          </FilterChip>
        ))}
      </span>
      <div
        className={cx(
          'ml-auto flex h-6 w-[220px] max-w-full min-w-[140px] items-center gap-1.5 rounded-[5px] border px-2 focus-within:border-wire',
          filter.text ? 'border-strong bg-field text-muted' : 'border-line text-faint',
        )}
      >
        <Search size={12} className="shrink-0" aria-hidden="true" />
        <input
          id="filter-text"
          aria-label="Find text in the lines and flows"
          value={filter.text}
          onChange={(e) => setFilter({ text: e.target.value })}
          placeholder="find"
          spellCheck={false}
          autoComplete="off"
          className="min-w-0 flex-1 bg-transparent font-mono text-[11px] text-fg placeholder:text-faint focus:outline-none"
        />
        {filter.text ? (
          <button type="button" aria-label="Clear the text filter" title="Clear (esc)" onClick={() => setFilter({ text: '' })} className="shrink-0 text-faint hover:text-fg">
            <X size={12} />
          </button>
        ) : (
          <Kbd bare>⌘F</Kbd>
        )}
      </div>
    </div>
  );
}
