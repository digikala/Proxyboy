import type { ReactNode } from 'react';
import { formatDuration } from '../../lib/format';
import type { FlowSummary } from '../../lib/types';
import { useUi } from '../../store/ui';
import { Caption } from '../../components/ui';

interface LastFlowsProps {
  /** "Last answered", "Last sent elsewhere". */
  caption: string;
  /** The rule's newest flows, newest first (`useRuleStats`). */
  flows: FlowSummary[];
  /** What stands between a flow's number and its duration: when it happened, or its path. */
  middle: (flow: FlowSummary) => ReactNode;
  /** A line under the list, on where the flows show up in capture. */
  note?: ReactNode;
}

/** The right rail of a rule's screen: the last flows the rule touched. Each opens in capture. */
export function LastFlows({ caption, flows, middle, note }: LastFlowsProps) {
  const openFlow = useUi((s) => s.openFlow);
  return (
    <>
      <Caption className="pb-0.5">{caption}</Caption>
      {flows.length === 0 && <p className="font-mono text-[11px] text-faint">none among the captured flows</p>}
      {flows.map((flow) => (
        <button
          key={flow.id}
          type="button"
          title={`Open flow #${flow.id} in capture`}
          onClick={() => openFlow(flow.id)}
          className="grid h-[30px] grid-cols-[40px_minmax(0,1fr)_auto] items-center gap-x-2.5 rounded-[5px] border border-line bg-panel px-2.5 text-left font-mono text-[12px] hover:border-strong"
        >
          <span className="text-faint">{flow.id}</span>
          <span className="truncate">{middle(flow)}</span>
          <span className="text-muted">{formatDuration(flow.durationMs)}</span>
        </button>
      ))}
      {note && <p className="mt-1 text-[12px] text-pretty text-muted">{note}</p>}
    </>
  );
}
