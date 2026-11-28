import { Copy, X } from 'lucide-react';
import { JsonTree } from '../../components/JsonTree';
import { Button, Caption, Card, IconButton, LevelBadge, Tag, cx } from '../../components/ui';
import { formatClock, formatDuration } from '../../lib/format';
import type { FlowSummary, TraceLine } from '../../lib/types';
import { useApp } from '../../store/app';
import { useDevices } from '../../store/devices';
import { useFlows } from '../../store/flows';
import { useUi } from '../../store/ui';
import { TOOL_OF_TAG } from '../tools';
import { TRACE_SNIPPET, localTraceUrl } from './addresses';
import { copyText, lineJson } from './copy';
import { FlowCode, LineTag } from './TraceList';
import { THIS_MACHINE } from '../../lib/platform';

/** The newest flow that arrived before `id`; flows and lines share one id sequence. */
function useFlowBefore(id: number): FlowSummary | null {
  return useFlows((s) => {
    const { order } = s;
    let lo = 0;
    let hi = order.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (order[mid] < id) lo = mid + 1;
      else hi = mid;
    }
    return lo > 0 ? (s.byId.get(order[lo - 1]) ?? null) : null;
  });
}

/** "from 192.168.1.44 (Pixel 8)" for a paired device, otherwise the sender and its address. */
function useSender(client: string, clientAddr: string): string {
  const device = useDevices((s) => s.list?.devices.find((d) => d.ip === client)?.name);
  if (device) return `from ${client} (${device})`;
  return clientAddr && clientAddr !== client ? `from ${client} (${clientAddr})` : `from ${client}`;
}

/** Puts the details away, so the list has the whole width; choosing a row brings them back. */
function CloseDetails() {
  const closeDetail = useUi((s) => s.closeDetail);
  return (
    <IconButton label="Close the details" onClick={closeDetail} className="-my-1 -mr-1.5 ml-auto h-6 w-6 shrink-0">
      <X size={14} />
    </IconButton>
  );
}

function LineDetail({ line }: { line: TraceLine }) {
  const before = useFlowBefore(line.id);
  const sender = useSender(line.client, line.clientAddr);
  const openFlow = useUi((s) => s.openFlow);
  const data = line.data == null ? null : JSON.stringify(line.data);
  // A line that was nothing but JSON has that JSON as its message; the tree shows it better.
  const onlyData = data !== null && line.message === data;
  return (
    <Card className="flex flex-col gap-2.5 p-4">
      <div className="flex items-center gap-2 font-mono text-[12px]">
        <span className="text-faint">#{line.id}</span>
        <LevelBadge level={line.level} />
        {line.tag !== null && <LineTag tag={line.tag} />}
        <CloseDetails />
      </div>
      <h2 className={cx('selectable break-words whitespace-pre-wrap', onlyData ? 'line-clamp-3 font-mono text-[13px] font-medium break-all' : 'text-[18px] font-semibold')}>{line.message || '(empty line)'}</h2>
      <div className="selectable font-mono text-[11px] text-faint">
        {formatClock(line.time)} · {sender}
      </div>
      {data !== null && (
        <div className="-mx-2 border-t border-line pt-1">
          <JsonTree text={data} />
        </div>
      )}
      <div className="flex flex-wrap gap-1.5">
        <Button variant="ghost" size="sm" onClick={() => copyText(line.message, 'Message')}>
          Copy message
        </Button>
        <Button variant="ghost" size="sm" onClick={() => copyText(lineJson(line), 'Trace line')}>
          Copy as JSON
        </Button>
      </div>
      {before && (
        <button
          type="button"
          onClick={() => openFlow(before.id)}
          title="Open this flow in capture"
          className="rounded-[5px] border border-strong px-2.5 py-2 text-left font-mono text-[12px] break-all text-fg hover:bg-hover"
        >
          <span className="mr-2 text-faint">just before</span>#{before.id} {before.method} <FlowCode flow={before} /> {before.path}
        </button>
      )}
    </Card>
  );
}

function FlowDetail({ flow }: { flow: FlowSummary }) {
  const sender = useSender(flow.client, '');
  const openFlow = useUi((s) => s.openFlow);
  return (
    <Card className="flex flex-col gap-2.5 p-4">
      <div className="flex flex-wrap items-center gap-2 font-mono text-[12px]">
        <span className="text-faint">#{flow.id}</span>
        <span className="font-semibold">{flow.method}</span>
        <FlowCode flow={flow} />
        {flow.tags.map((tag, index) => (
          <Tag key={index}>{TOOL_OF_TAG[tag]}</Tag>
        ))}
        <CloseDetails />
      </div>
      <div className="selectable font-mono text-[14px] font-medium break-all">{flow.url}</div>
      <div className="selectable font-mono text-[11px] text-faint">{[formatClock(flow.startedAt), flow.state === 'pending' ? 'pending' : formatDuration(flow.durationMs), sender].filter(Boolean).join(' · ')}</div>
      {flow.state === 'failed' && flow.error && <div className="font-mono text-[12px] break-words text-err">{flow.error}</div>}
      <div>
        <Button onClick={() => openFlow(flow.id)}>
          Open in capture <span className="text-faint">↩</span>
        </Button>
      </div>
    </Card>
  );
}

/** The focused row in full: a trace line, or a flow in short. */
function Selected() {
  const focusedId = useUi((s) => s.focusedId);
  const line = useFlows((s) => (focusedId === null ? undefined : s.traceLines.get(focusedId)));
  const flow = useFlows((s) => (focusedId === null ? undefined : s.byId.get(focusedId)));
  if (line) return <LineDetail line={line} />;
  if (flow) return <FlowDetail flow={flow} />;
  return <Card className="p-4 text-[13px] text-faint">Select a line to read it in full, with its data and the flow just before it.</Card>;
}

/** How an app sends a line, or that the engine is not taking any. */
function SendALine() {
  const port = useApp((s) => s.status?.port ?? 9090);
  const accepting = useApp((s) => s.settings?.acceptTraceLines !== false);
  const openConnect = useUi((s) => s.openConnect);
  return (
    <section className="flex flex-col gap-2">
      <Caption>Send a line from your app</Caption>
      {!accepting && (
        <p className="text-[12px] text-warn">
          Lines from apps are dropped while “Accept trace lines from apps” is off in{' '}
          <button type="button" onClick={() => openConnect('settings')} className="text-wire hover:underline">
            Settings
          </button>
          .
        </p>
      )}
      <div className="relative">
        <pre className="selectable m-0 rounded-lg border border-line bg-panel py-3 pr-10 pl-3.5 font-mono text-[12px] leading-[1.6] break-words whitespace-pre-wrap text-fg">{TRACE_SNIPPET}</pre>
        <IconButton label="Copy the snippet" onClick={() => copyText(TRACE_SNIPPET, 'Snippet')} className="absolute top-1.5 right-1.5 h-6 w-6">
          <Copy size={13} />
        </IconButton>
      </div>
      <p className="text-[12px] text-pretty text-muted">
        Code on {THIS_MACHINE} that does not use the proxy posts to <span className="selectable font-mono text-fg">{localTraceUrl(port)}</span> instead. Plain text works too.
      </p>
    </section>
  );
}

/** The column beside the list. */
export function TraceDetail() {
  return (
    <aside aria-label="Selected line" className="flex min-h-0 flex-col gap-4 overflow-y-auto">
      <Selected />
      <SendALine />
    </aside>
  );
}
