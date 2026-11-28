import { useMemo } from 'react';
import { StatusBar } from '../../components/StatusBar';
import { Segmented } from '../../components/ui';
import { useTraceRows } from '../../store/derived';
import { useFlows } from '../../store/flows';
import { useUi } from '../../store/ui';
import { TraceDetail } from './TraceDetail';
import { TraceFilters } from './TraceFilters';
import { TraceList } from './TraceList';

const plural = (n: number, one: string, many: string) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;

/** Trace: the lines an app sends, between the flows it makes, in the order they happened. */
export function TraceScreen() {
  const rows = useTraceRows();
  const total = useFlows((s) => s.traceLines.size);
  const showRequests = useUi((s) => s.traceFilter.showRequests);
  const setFilter = useUi((s) => s.setTraceFilter);
  const selectedCount = useUi((s) => s.selected.size);
  const setView = useUi((s) => s.setView);
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  // Closed details leave the column only while there is a row they would show: once the
  // rows are cleared, the column is back with how to send a line.
  const detailClosed = useUi((s) => s.detailClosed);
  const focusedId = useUi((s) => s.focusedId);
  const hasFocused = useFlows((s) => focusedId !== null && (s.traceLines.has(focusedId) || s.byId.has(focusedId)));
  const shown = useMemo(() => rows.reduce((n, row) => n + (row.kind === 'line' ? 1 : 0), 0), [rows]);

  return (
    <>
      <main className="flex min-h-0 flex-1 flex-col gap-5 px-6 py-5">
        <div className="flex flex-wrap items-center gap-3">
          <h1 className="text-[17px] font-semibold">Trace</h1>
          <p className="min-w-0 flex-[1_1_320px] text-[13px] text-muted">What your app said it was doing, between the calls it made.</p>
          <Segmented
            label="Show"
            options={[
              { id: 'all', label: 'Lines and flows' },
              { id: 'lines', label: 'Lines only' },
            ]}
            value={showRequests ? 'all' : 'lines'}
            onChange={(id) => setFilter({ showRequests: id === 'all' })}
          />
        </div>
        <TraceFilters />
        <div className="flex min-h-0 flex-1 gap-5">
          <div className="min-h-0 min-w-0 flex-1">
            <TraceList rows={rows} />
          </div>
          {!(detailClosed && hasFocused) && (
            <div className="flex min-h-0 w-[320px] shrink-0 max-[1100px]:w-[280px] flex-col">
              <TraceDetail />
            </div>
          )}
        </div>
      </main>
      <StatusBar
        follow
        hints={[
          { keys: '⌘K', does: 'command', onClick: () => setCommandOpen(true) },
          { keys: '⌘F', does: 'find', onClick: () => document.getElementById('filter-text')?.focus() },
          { keys: 'esc', does: 'capture', onClick: () => setView('capture') },
        ]}
      >
        {selectedCount > 1 && `${selectedCount} selected · `}
        {shown === total ? plural(total, 'trace line', 'trace lines') : `${shown.toLocaleString('en-US')} of ${plural(total, 'trace line', 'trace lines')}`} · the newest 10,000 are kept · clear removes them with
        the flows
      </StatusBar>
    </>
  );
}
