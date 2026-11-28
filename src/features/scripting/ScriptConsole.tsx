import { useEffect, useRef, useState } from 'react';
import { getBackend } from '../../lib/backend';
import { formatClock } from '../../lib/format';
import type { ScriptLogEntry } from '../../lib/types';
import { Button, Caption, Card, cx } from '../../components/ui';

/** How often the console asks the engine for new lines while the screen is open. */
const CONSOLE_POLL_MS = 700;
const MAX_CONSOLE_LINES = 500;

const LEVEL_CLASS: Record<ScriptLogEntry['level'], string> = {
  log: 'text-muted',
  info: 'text-muted',
  warn: 'text-warn',
  error: 'text-err',
};

/** The message of a warning or an error takes its level's colour; the rest is plain text. */
const MESSAGE_CLASS: Record<ScriptLogEntry['level'], string> = {
  log: 'text-fg',
  info: 'text-fg',
  warn: 'text-warn',
  error: 'text-err',
};

/** Where a line came from: the engine records the phase and the URL of the flow, not its id. */
function origin(entry: ScriptLogEntry): string {
  let path = entry.url;
  try {
    const url = new URL(entry.url);
    path = url.pathname + url.search;
  } catch {
    // Not a full URL: show it as it came.
  }
  return `${entry.phase === 'request' ? 'request' : 'response'} ${path}`;
}

/** What one script logged, newest at the bottom, refreshed while it is shown. */
export function ScriptConsole({ ruleId }: { ruleId: string }) {
  const [entries, setEntries] = useState<ScriptLogEntry[]>([]);
  const lastSeq = useRef(0);
  const list = useRef<HTMLDivElement>(null);
  const pinnedToBottom = useRef(true);

  useEffect(() => {
    let cancelled = false;
    const poll = async () => {
      try {
        const fresh = await (await getBackend()).getScriptLogs(lastSeq.current);
        if (cancelled || fresh.length === 0) return;
        lastSeq.current = fresh[fresh.length - 1].seq;
        const mine = fresh.filter((entry) => entry.ruleId === ruleId);
        if (mine.length) setEntries((previous) => [...previous, ...mine].slice(-MAX_CONSOLE_LINES));
      } catch {
        // The next poll tries again; a console that briefly lags is not worth a toast.
      }
    };
    void poll();
    const timer = setInterval(poll, CONSOLE_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [ruleId]);

  // Follow new output unless the user has scrolled up to read something.
  useEffect(() => {
    const el = list.current;
    if (el && pinnedToBottom.current) el.scrollTop = el.scrollHeight;
  }, [entries]);

  const clear = async () => {
    // The engine keeps one console for all scripts, so this empties it for every script.
    await (await getBackend()).clearScriptLogs();
    setEntries([]);
    pinnedToBottom.current = true;
  };

  return (
    <Card className="overflow-hidden">
      <div className="flex items-center gap-3 border-b border-line px-3 py-2">
        <Caption>Console</Caption>
        <Button variant="ghost" size="xs" className="ml-auto" onClick={() => void clear()} disabled={entries.length === 0}>
          Clear
        </Button>
      </div>
      {entries.length === 0 ? (
        <p className="px-3.5 py-3 text-[12px] text-faint">Nothing logged yet: what the script passes to console.log(), and the errors it throws, show here.</p>
      ) : (
        <div
          ref={list}
          role="log"
          aria-label="Console of this script"
          onScroll={(e) => {
            const el = e.currentTarget;
            pinnedToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
          className="selectable max-h-[240px] overflow-auto py-1.5 font-mono text-[12px]"
        >
          {entries.map((entry) => (
            <div key={entry.seq} className="grid min-h-6 grid-cols-[96px_44px_minmax(0,1fr)_auto] items-start gap-x-3 px-3.5 py-[3px]">
              <span className="text-faint">{formatClock(entry.time)}</span>
              <span className={cx('font-semibold', LEVEL_CLASS[entry.level] ?? 'text-muted')}>{entry.level}</span>
              <span className={cx('whitespace-pre-wrap [overflow-wrap:anywhere]', MESSAGE_CLASS[entry.level] ?? 'text-fg')}>{entry.message}</span>
              <span className="max-w-[260px] truncate text-faint" title={`${entry.phase === 'request' ? 'onRequest' : 'onResponse'} · ${entry.url}`}>
                {origin(entry)}
              </span>
            </div>
          ))}
        </div>
      )}
    </Card>
  );
}
