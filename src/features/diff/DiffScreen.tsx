import { useEffect, useMemo, useRef, useState } from 'react';
import { ArrowLeftRight } from 'lucide-react';
import { CodeView, type CodeMark } from '../../components/CodeView';
import { StatusBar } from '../../components/StatusBar';
import { Button, Caption, Checkbox, Field, Segmented, Select, cx } from '../../components/ui';
import { getBackend } from '../../lib/backend';
import { formatBytes, prettyJson } from '../../lib/format';
import { diffJson, type JsonDiff } from '../../lib/jsonDiff';
import { flowSource, useCompare, type ComparePart, type CompareSideId, type LoadedSide } from '../../store/compare';
import { useFlows } from '../../store/flows';
import { useUi } from '../../store/ui';
import { DiffList } from './DiffList';
import { changeOf, countKinds, displayPath, flowOption, hasJsonBody, parseSide, sideCaption, sideName, statusText, textMarks, type Parsed } from './diffParts';

/** Typing pauses this long before both sides are parsed and compared again. */
const COMPARE_DELAY_MS = 200;
/** The side pickers list at most this many flows, newest first: a select of thousands is no help. */
const MAX_FLOW_OPTIONS = 500;

const SIDES: CompareSideId[] = ['left', 'right'];
const SIDE_NAME: Record<CompareSideId, string> = { left: 'Left', right: 'Right' };
const PART_NOUN: Record<ComparePart, string> = { response: 'answer', request: 'request' };

function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

function isTyping(target: EventTarget | null): boolean {
  return !!(target as HTMLElement | null)?.closest?.('input, textarea, select, [contenteditable="true"], .cm-editor');
}

const toast = (message: string) => useUi.getState().showToast(message);

/** Fills a side with one body of a captured flow. False when there was nothing to fill it with. */
async function loadFlow(side: CompareSideId, id: number, part: ComparePart): Promise<boolean> {
  const detail = await (await getBackend()).getFlow(id);
  if (!detail) {
    toast(`Flow #${id} is no longer captured`);
    return false;
  }
  const text = (part === 'request' ? detail.requestBody : detail.responseBody)?.text ?? '';
  if (!text.trim()) {
    toast(`Flow #${id} has no ${PART_NOUN[part]} body`);
    return false;
  }
  useCompare.getState().load(side, { text: prettyJson(text), source: flowSource(part, detail) });
  return true;
}

/** Answers or requests: sides that came from flows are filled again with the other body. */
function switchPart(part: ComparePart) {
  const state = useCompare.getState();
  state.setPart(part);
  for (const side of SIDES) {
    const origin = state[side].origin;
    if (origin.kind === 'flow' && origin.part !== part) void loadFlow(side, origin.id, part);
  }
}

async function openFile(side: CompareSideId) {
  const backend = await getBackend();
  const path = await backend.pickFile();
  if (!path) return;
  try {
    useCompare.getState().load(side, { text: prettyJson(await backend.readTextFile(path)), source: path });
  } catch (error) {
    toast(String(error));
  }
}

function formatSide(side: CompareSideId) {
  const parsed = parseSide(useCompare.getState()[side].text);
  if (parsed.state === 'ok') useCompare.getState().setText(side, JSON.stringify(parsed.value, null, 2));
  else toast(`The ${side} side is not valid JSON`);
}

function copy(text: string) {
  void navigator.clipboard.writeText(text).then(
    () => toast(`Copied ${text}`),
    () => toast('Could not copy to the clipboard'),
  );
}

// ---------------------------------------------------------------- the sides' sources

/** The captured flows a side can be filled from: those with a JSON body of the chosen kind, newest first. */
function useFlowOptions(part: ComparePart): { id: number; label: string }[] {
  const version = useFlows((s) => s.version);
  return useMemo(() => {
    const { byId, order } = useFlows.getState();
    const out: { id: number; label: string }[] = [];
    for (let k = order.length - 1; k >= 0 && out.length < MAX_FLOW_OPTIONS; k--) {
      const flow = byId.get(order[k]);
      if (flow && hasJsonBody(flow, part)) out.push({ id: flow.id, label: flowOption(flow) });
    }
    return out;
    // `version` changes whenever the flows do; the map itself is mutated in place.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version, part]);
}

function SourcePicker({ side, state, options }: { side: CompareSideId; state: LoadedSide; options: { id: number; label: string }[] }) {
  const { origin, text } = state;
  const value = origin.kind === 'flow' ? `flow:${origin.id}` : origin.kind;
  // The side's own flow stays listed when it has left the list (dropped, or no JSON body of this kind).
  const ownFlow =
    origin.kind === 'flow' && !options.some((o) => o.id === origin.id)
      ? (() => {
          const flow = useFlows.getState().byId.get(origin.id);
          return { id: origin.id, label: flow ? flowOption(flow) : `#${origin.id} · no longer captured` };
        })()
      : null;
  return (
    <Field label={SIDE_NAME[side]} className="min-w-0 flex-[1_1_280px]">
      <Select
        value={value}
        onChange={(e) => {
          const next = e.target.value;
          if (next === 'pasted') useCompare.getState().detach(side);
          else if (next.startsWith('flow:')) void loadFlow(side, Number(next.slice(5)), useCompare.getState().part);
        }}
        className="w-full min-w-0 truncate"
      >
        <option value="pasted">{origin.kind === 'pasted' && !text.trim() ? 'Pick a flow, paste JSON or open a file' : 'Pasted text'}</option>
        {origin.kind === 'file' && <option value="file">{`File · ${origin.path}`}</option>}
        {ownFlow && <option value={`flow:${ownFlow.id}`}>{ownFlow.label}</option>}
        {options.map((option) => (
          <option key={option.id} value={`flow:${option.id}`}>
            {option.label}
          </option>
        ))}
      </Select>
    </Field>
  );
}

// ---------------------------------------------------------------- the card

/** The caption over one side, with what can be done to it. */
function SideHeader({ side, state }: { side: CompareSideId; state: LoadedSide }) {
  const edited = state.text !== state.original;
  // For a flow, the source carries its method and address after the id.
  const address = state.origin.kind === 'flow' ? state.source.split(' · ').slice(1).join(' · ') : '';
  return (
    <div className="flex min-w-0 items-center gap-1.5 px-2.5">
      <Caption className="shrink-0">{sideCaption(state.origin, edited)}</Caption>
      <span className="min-w-0 flex-1 truncate font-mono text-[10px] text-faint" title={state.source || undefined}>
        {address && `· ${address}`}
      </span>
      <Button variant="ghost" size="xs" onClick={() => void openFile(side)} aria-label={`Open a file on the ${side} side`}>
        Open file
      </Button>
      <Button variant="ghost" size="xs" onClick={() => formatSide(side)} disabled={!state.text.trim()} aria-label={`Format the ${side} side`}>
        Format
      </Button>
      <Button variant="ghost" size="xs" onClick={() => useCompare.getState().load(side, { text: '', source: '' })} disabled={!state.text} aria-label={`Clear the ${side} side`}>
        Clear
      </Button>
    </div>
  );
}

function CardHeader({ left, right }: { left: LoadedSide; right: LoadedSide }) {
  const swap = useCompare((s) => s.swap);
  return (
    <div className="sticky top-0 z-10 grid h-8 min-w-[720px] grid-cols-[34px_minmax(0,1fr)_30px_minmax(0,1fr)] items-center border-b border-line bg-panel">
      <span />
      <SideHeader side="left" state={left} />
      <button
        type="button"
        title="Swap sides"
        aria-label="Swap sides"
        onClick={swap}
        className="mx-auto flex h-[22px] w-[22px] items-center justify-center rounded-[4px] border border-strong text-muted hover:bg-hover hover:text-fg"
      >
        <ArrowLeftRight size={12} />
      </button>
      <SideHeader side="right" state={right} />
    </div>
  );
}

/** The parser's verdict under a side's text area, as the old dialog had it. */
function EditorStatus({ text, parsed }: { text: string; parsed: Parsed }) {
  return (
    <div role="status" className="flex h-6 shrink-0 items-center gap-1.5 border-t border-line px-2.5 font-mono text-[11px]">
      {parsed.state === 'empty' && <span className="text-faint">Paste or type JSON, or open a file</span>}
      {parsed.state === 'error' && (
        <span className="truncate text-err" title={parsed.message}>
          {parsed.message}
        </span>
      )}
      {parsed.state === 'ok' && <span className="text-muted">Valid JSON · {formatBytes(new Blob([text]).size)}</span>}
    </div>
  );
}

type SideMarks = { text: string; ranges: CodeMark[] };

/** The differences inside each side's text, from the texts the comparison was made of. */
function useTextMarks(diff: JsonDiff | null, texts: Record<CompareSideId, string>): Record<CompareSideId, SideMarks | undefined> {
  return useMemo(() => {
    const of = (side: CompareSideId): SideMarks | undefined =>
      diff ? { text: texts[side], ranges: textMarks(diff, side, texts[side]).map((m) => ({ from: m.from, to: m.to, className: `cm-diff-${m.kind}` })) } : undefined;
    return { left: of('left'), right: of('right') };
  }, [diff, texts]);
}

function Editors({
  left,
  right,
  parsed,
  marks,
}: {
  left: LoadedSide;
  right: LoadedSide;
  parsed: Record<CompareSideId, Parsed>;
  marks: Record<CompareSideId, SideMarks | undefined>;
}) {
  const setText = useCompare((s) => s.setText);
  return (
    // The row is pinned to the card's height; an auto row would grow with the editors' content.
    <div className="grid min-h-0 min-w-[720px] flex-1 grid-cols-[34px_minmax(0,1fr)_30px_minmax(0,1fr)] grid-rows-[minmax(0,1fr)]">
      {SIDES.map((side) => (
        <div key={side} className={cx('flex min-h-0 min-w-0 flex-col bg-field', side === 'left' ? 'col-start-2' : 'col-start-4')} aria-label={`${SIDE_NAME[side]} side`} role="group">
          <div className="min-h-0 flex-1">
            <CodeView value={(side === 'left' ? left : right).text} language="json" onChange={(value) => setText(side, value)} marks={marks[side]} />
          </div>
          <EditorStatus text={(side === 'left' ? left : right).text} parsed={parsed[side]} />
        </div>
      ))}
    </div>
  );
}

/** Why there is nothing to show yet: one sentence per side that is empty or broken. */
function Problems({ parsed }: { parsed: Record<CompareSideId, Parsed> }) {
  if (parsed.left.state === 'empty' && parsed.right.state === 'empty') {
    return <p className="px-4 py-6 text-center text-faint">Pick a captured flow for each side, paste JSON or open a file.</p>;
  }
  return (
    <div className="flex flex-col gap-1.5 px-4 py-6 text-center">
      {SIDES.map((side) => {
        const p = parsed[side];
        if (p.state === 'empty') return <p key={side} className="text-faint">{`The ${side} side is empty: pick a flow, paste JSON or open a file.`}</p>;
        if (p.state === 'error') return <p key={side} className="text-err">{`The ${side} side is not valid JSON: ${p.message}`}</p>;
        return null;
      })}
    </div>
  );
}

// ---------------------------------------------------------------- the bar under the card

function CurrentBar({ diff, current, go }: { diff: JsonDiff; current: number; go: (index: number) => void }) {
  const total = diff.differences.length;
  const difference = current >= 0 ? diff.differences[current] : undefined;
  if (total === 0 || !difference) {
    return (
      <div aria-live="polite" className="shrink-0 rounded-lg border border-line bg-panel px-3.5 py-2.5 font-mono text-[12px] text-muted">
        The two documents are the same.
      </div>
    );
  }
  const { from, to } = changeOf(diff, difference);
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-3 rounded-lg border border-wire bg-wire-bg px-3.5 py-2.5 font-mono text-[12px]">
      <span aria-live="polite" aria-atomic="true" className="flex min-w-0 flex-[1_1_240px] flex-wrap items-center gap-x-3 gap-y-1">
        <span className="shrink-0 text-muted">
          {current + 1} of {total}
        </span>
        <span className="min-w-0 truncate font-semibold" title={difference.path}>
          {displayPath(difference.path)}
        </span>
        <span className="min-w-0 truncate">
          {difference.kind === 'added' && (
            <>
              <span className="text-faint">added</span> <span className="font-semibold text-wire">{to}</span>
            </>
          )}
          {difference.kind === 'removed' && (
            <>
              <span className="text-faint">removed</span> <span className="text-err line-through">{from}</span>
            </>
          )}
          {difference.kind === 'changed' && (
            <>
              <span className="text-muted">{from}</span> <span className="text-faint">→</span> <span className="font-semibold text-wire">{to}</span>
            </>
          )}
        </span>
      </span>
      <span className="ml-auto flex shrink-0 gap-1.5">
        <Button variant="ghost" size="sm" className="px-2" aria-label="Previous difference" title="Previous difference (↑)" onClick={() => go(current - 1)}>
          ↑
        </Button>
        <Button variant="ghost" size="sm" className="px-2" aria-label="Next difference" title="Next difference (↓)" onClick={() => go(current + 1)}>
          ↓
        </Button>
        <Button variant="ghost" size="sm" onClick={() => copy(difference.path)} title={`Copy ${difference.path}`}>
          Copy path
        </Button>
      </span>
    </div>
  );
}

// ---------------------------------------------------------------- the screen

/** Diff: two JSON documents side by side, with what was added, removed and changed. */
export function DiffScreen() {
  const setView = useUi((s) => s.setView);
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  const left = useCompare((s) => s.left);
  const right = useCompare((s) => s.right);
  const part = useCompare((s) => s.part);
  const sortKeys = useCompare((s) => s.sortKeys);
  const setSortKeys = useCompare((s) => s.setSortKeys);
  const showUnchanged = useCompare((s) => s.showUnchanged);
  const setShowUnchanged = useCompare((s) => s.setShowUnchanged);
  const editing = useCompare((s) => s.editing);
  const setEditing = useCompare((s) => s.setEditing);
  const options = useFlowOptions(part);

  const leftText = useDebounced(left.text, COMPARE_DELAY_MS);
  const rightText = useDebounced(right.text, COMPARE_DELAY_MS);
  const parsedLeft = useMemo(() => parseSide(leftText), [leftText]);
  const parsedRight = useMemo(() => parseSide(rightText), [rightText]);
  const parsed = useMemo(() => ({ left: parsedLeft, right: parsedRight }), [parsedLeft, parsedRight]);
  const diff = useMemo(
    () => (parsedLeft.state === 'ok' && parsedRight.state === 'ok' ? diffJson(parsedLeft.value, parsedRight.value, { sortKeys }) : null),
    [parsedLeft, parsedRight, sortKeys],
  );
  const total = diff?.differences.length ?? 0;
  const compared = useMemo(() => ({ left: leftText, right: rightText }), [leftText, rightText]);
  const marks = useTextMarks(editing ? diff : null, compared);

  // The first difference is current from the start, so the bar always has one to show.
  const [current, setCurrent] = useState(0);
  const [scrollTo, setScrollTo] = useState<{ diff: number } | null>(null);
  useEffect(() => setCurrent(0), [diff]);
  const go = (index: number) => {
    if (total === 0) return;
    const next = ((index % total) + total) % total;
    setCurrent(next);
    setScrollTo({ diff: next });
  };

  // ↓ and ↑ step through the differences while the keyboard is not writing somewhere.
  const keys = useRef({ go, current, active: false });
  keys.current = { go, current, active: !!diff && total > 0 && !editing };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      const ui = useUi.getState();
      if (!keys.current.active || ui.commandOpen || ui.dialog !== null || isTyping(e.target)) return;
      e.preventDefault();
      keys.current.go(keys.current.current + (e.key === 'ArrowDown' ? 1 : -1));
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const card = useRef<HTMLDivElement>(null);
  const toggleEditing = () => {
    const next = !editing;
    setEditing(next);
    if (!next) return;
    // Straight into the side that still needs text, else the left one.
    const target = !left.text.trim() || right.text.trim() ? 0 : 1;
    requestAnimationFrame(() => card.current?.querySelectorAll<HTMLElement>('.cm-content')[target]?.focus());
  };

  const counts = diff ? countKinds(diff) : null;
  const leftName = sideName(left.origin, left.text);
  const rightName = sideName(right.origin, right.text);
  const empty = !left.text.trim() && !right.text.trim();
  const problem = SIDES.map((side) => {
    const p = parsed[side];
    return p.state === 'error' ? `the ${side} side is not valid JSON` : p.state === 'empty' && !empty ? `the ${side} side is empty` : null;
  }).find(Boolean);

  return (
    <>
      <main className="flex min-h-0 flex-1 flex-col gap-5 overflow-auto px-6 py-5">
        <div className="flex shrink-0 flex-wrap items-center gap-3">
          <h1 className="m-0 min-w-0 flex-[1_1_320px] truncate font-mono text-[17px] font-medium">
            {empty ? (
              'Diff'
            ) : (
              <>
                {leftName} <span className="text-faint">against</span> {rightName}
              </>
            )}
          </h1>
          {counts && (
            <div className="flex flex-wrap gap-2 font-mono text-[12px]">
              <span className="rounded-[3px] border border-strong px-2 py-0.5">
                <span className="font-semibold">+</span> {counts.added} added
              </span>
              <span className="rounded-[3px] border border-strong px-2 py-0.5 text-err">
                <span className="font-semibold">−</span> {counts.removed} removed
              </span>
              <span className="rounded-[3px] border border-strong px-2 py-0.5 text-wire">
                <span className="font-semibold">~</span> {counts.changed} changed
              </span>
            </div>
          )}
        </div>

        <div className="flex shrink-0 flex-wrap items-end gap-3">
          <SourcePicker side="left" state={left} options={options} />
          <SourcePicker side="right" state={right} options={options} />
          <Segmented
            label="Compare"
            value={part}
            onChange={switchPart}
            options={[
              { id: 'response', label: 'Answers' },
              { id: 'request', label: 'Requests' },
            ]}
          />
          <Button className="h-[30px]" aria-pressed={editing} onClick={toggleEditing}>
            {editing ? 'Show differences' : 'Paste JSON…'}
          </Button>
          <div className="flex h-[30px] items-center gap-4">
            <span title="Lay out object members alphabetically. Member order never counts as a difference.">
              <Checkbox checked={sortKeys} onChange={setSortKeys} label="Sort keys" />
            </span>
            <Checkbox checked={showUnchanged} onChange={setShowUnchanged} label="Show unchanged lines" />
          </div>
        </div>

        <div ref={card} className={cx('flex min-h-[160px] flex-col overflow-hidden rounded-lg border border-line bg-panel', editing ? 'flex-1' : 'shrink')}>
          {editing ? (
            <div className="flex min-h-0 flex-1 flex-col overflow-x-auto">
              <CardHeader left={left} right={right} />
              <Editors left={left} right={right} parsed={parsed} marks={marks} />
            </div>
          ) : diff ? (
            <DiffList diff={diff} showUnchanged={showUnchanged} current={current} onPick={setCurrent} scrollTo={scrollTo} header={<CardHeader left={left} right={right} />} />
          ) : (
            <div className="min-h-0 overflow-auto">
              <CardHeader left={left} right={right} />
              <Problems parsed={parsed} />
            </div>
          )}
        </div>

        {diff && !editing && <CurrentBar diff={diff} current={current} go={go} />}
      </main>
      <StatusBar
        hints={[
          { keys: '⌘K', does: 'command', onClick: () => setCommandOpen(true) },
          { keys: '↓', does: 'next difference', onClick: () => go(current + 1) },
          { keys: '↑', does: 'previous', onClick: () => go(current - 1) },
          { keys: 'esc', does: 'capture', onClick: () => setView('capture') },
        ]}
      >
        {statusText(diff, sortKeys, problem ?? null)}
      </StatusBar>
    </>
  );
}
