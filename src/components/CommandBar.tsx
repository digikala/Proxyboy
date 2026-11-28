import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { runCommand } from '../features/commands';
import { diffWith, redirectFromFlow, scriptFromFlow, mockFromFlow } from '../features/flowActions';
import { liveRules } from '../features/tools';
import { getBackend } from '../lib/backend';
import { VERBS, completeWord, matchingVerbs, nextStep, parseCommand, storedPattern, withSlotValue, type Command, type Parsed, type Slot, type Verb, type VerbInfo } from '../lib/command';
import { countMatching, suggestUrls, type UrlSuggestion } from '../lib/commandSuggest';
import type { FlowSummary } from '../lib/types';
import { useApp } from '../store/app';
import { useDevices } from '../store/devices';
import { useFlows } from '../store/flows';
import { useMcp } from '../store/mcp';
import { useUi } from '../store/ui';
import { Kbd, Tag, cx } from './ui';

const LIST_ID = 'command-list';
const rowId = (index: number) => `command-row-${index}`;
const plural = (count: number, one: string, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

// ---------------------------------------------------------------- what the list holds

/** One line of the list. Every kind can be reached with ↑ and ↓ and with the mouse. */
type Row =
  /** Something to do with the focused flow: runs at once. */
  | { kind: 'flow'; verb: string; does: string; keys: string; run: () => void }
  /** A verb: Tab starts it, Enter runs it when it needs nothing more. */
  | { kind: 'verb'; info: VerbInfo }
  /** What Enter does with input that is no verb: jump to a flow, or find the text. */
  | { kind: 'enter'; text: string; command: Command }
  /** An endpoint among the captured flows, for the URL being typed. */
  | { kind: 'url'; suggestion: UrlSuggestion }
  /** One of the fixed words the slot takes. */
  | { kind: 'choice'; word: string }
  /** How a mock answers: from the last captured answer, a file or a folder. */
  | { kind: 'answer'; label: string; source: 'captured' | 'file' | 'folder' };

interface Section {
  caption?: string;
  rows: Row[];
}

/** What a verb is doing right now, for the right edge of its row. `on` is what earns the signal colour. */
function useLiveStates(): Partial<Record<Verb, { text: string; on: boolean }>> {
  const rules = useApp((s) => s.rules);
  const status = useApp((s) => s.status);
  const skipped = useApp((s) => s.settings?.sslExclude.length ?? 0);
  const devices = useDevices((s) => s.list?.devices.length ?? 0);
  const lines = useFlows((s) => s.traceLines.size);
  const mcp = useMcp((s) => s.status);
  const follow = useUi((s) => s.follow);
  const live = liveRules(rules, status);
  const rulesOn = (count: number) => ({ text: count > 0 ? `${count} on` : 'none on', on: count > 0 });
  return {
    capture: status ? { text: status.capturing ? 'recording' : 'paused', on: status.capturing } : undefined,
    mock: rulesOn(live.mock),
    redirect: rulesOn(live.redirect),
    script: rulesOn(live.script),
    expose: { text: live.ports.length > 0 ? plural(live.ports.length, 'port') : 'no ports', on: live.ports.length > 0 },
    pair: { text: plural(devices, 'device'), on: false },
    trace: { text: plural(lines, 'line'), on: false },
    skip: { text: plural(skipped, 'host'), on: false },
    delegate: mcp ? { text: mcp.running ? 'on' : mcp.enabled ? 'not running' : 'off', on: mcp.running } : undefined,
    follow: { text: follow ? 'on' : 'off', on: follow },
  };
}

/** A value that changes many times a second, passed on at most once per `ms`. */
function useSteady<T>(value: T, ms: number): T {
  const [steady, setSteady] = useState(value);
  const last = useRef(0);
  useEffect(() => {
    const timer = setTimeout(
      () => {
        last.current = Date.now();
        setSteady(value);
      },
      Math.max(0, ms - (Date.now() - last.current)),
    );
    return () => clearTimeout(timer);
  }, [value, ms]);
  return steady;
}

// The artboard names the file ("saved as banner.json"). The engine names an editor-managed
// file after its rule, so no name is promised here.
const ANSWERS: Extract<Row, { kind: 'answer' }>[] = [
  { kind: 'answer', source: 'captured', label: 'The last answer the server gave, saved as a file to edit' },
  { kind: 'answer', source: 'file', label: 'A file you choose' },
  { kind: 'answer', source: 'folder', label: 'A folder: the rest of the path picks the file' },
];

/** What the footer says a rule for this URL would do to the flows it matches. */
const WOULD: Partial<Record<Verb, string>> = { mock: 'would be answered locally', redirect: 'would be sent elsewhere', script: 'would run through a script' };

// ---------------------------------------------------------------- rows

const rowLook = (active: boolean) => cx('w-full px-4 text-left', active && 'bg-select');

function RowButton({ index, active, onPick, onPoint, className, children }: { index: number; active: boolean; onPick: () => void; onPoint: () => void; className: string; children: ReactNode }) {
  return (
    <button
      id={rowId(index)}
      type="button"
      role="option"
      aria-selected={active}
      tabIndex={-1}
      // The field keeps the focus: a click on a row must not take it.
      onMouseDown={(e) => e.preventDefault()}
      onMouseMove={onPoint}
      onClick={onPick}
      className={cx(rowLook(active), className)}
    >
      {children}
    </button>
  );
}

function RowContent({ row, active, live }: { row: Row; active: boolean; live: ReturnType<typeof useLiveStates> }) {
  switch (row.kind) {
    case 'flow':
      return (
        <>
          <span className="font-mono font-semibold text-signal-fg">{row.verb}</span>
          <span className="truncate">{row.does}</span>
          <Kbd>{row.keys}</Kbd>
        </>
      );
    case 'verb': {
      const state = live[row.info.verb];
      return (
        <>
          <span className="font-mono font-semibold">{row.info.verb}</span>
          <span className="truncate font-mono text-[12px] text-muted">{row.info.syntax}</span>
          <span className="truncate text-muted">{row.info.does}</span>
          <span className={cx('truncate text-right font-mono text-[11px]', state?.on ? 'text-signal-fg' : 'text-faint')}>{state?.text}</span>
        </>
      );
    }
    case 'enter':
      return (
        <>
          <span className="font-mono text-faint">↵</span>
          <span className="truncate">{row.text}</span>
        </>
      );
    case 'url': {
      const { method, label, typed, count, below } = row.suggestion;
      const [from, to] = typed ?? [0, 0];
      return (
        <>
          <span className="text-muted">{method}</span>
          <span className="truncate text-muted">
            {label.slice(0, from)}
            <span className="font-semibold text-fg">{label.slice(from, to)}</span>
            {label.slice(to)}
          </span>
          <span className="text-[11px] text-muted">{below ? `everything below, ${plural(count, 'flow')}` : plural(count, 'flow')}</span>
          {/* Keeps its place on every row, so the counts stay in one column. */}
          <Kbd className={cx(!active && 'invisible')}>tab</Kbd>
        </>
      );
    }
    case 'choice':
      return <span className="font-mono">{row.word}</span>;
    case 'answer':
      return (
        <>
          <span className="font-mono text-faint">→</span>
          <span className="truncate">{row.label}</span>
        </>
      );
  }
}

/** A section's caption. Written in capitals rather than transformed: a host in it keeps its case. */
function SectionCaption({ children }: { children: ReactNode }) {
  return <div className="px-4 pt-3 pb-1 font-mono text-[10px] tracking-[0.08em] text-faint">{children}</div>;
}

/** The grid of each kind of row, as drawn. */
const ROW_GRID: Record<Row['kind'], string> = {
  flow: 'grid h-[34px] grid-cols-[96px_minmax(0,1fr)_auto] items-center gap-x-3 text-[13px]',
  verb: 'grid h-[34px] grid-cols-[96px_minmax(0,1.1fr)_minmax(0,1fr)_84px] items-center gap-x-3 text-[13px]',
  enter: 'grid h-[34px] grid-cols-[44px_minmax(0,1fr)] items-center gap-x-3 text-[13px]',
  url: 'grid h-9 grid-cols-[52px_minmax(0,1fr)_auto_auto] items-center gap-x-3 font-mono text-[13px]',
  choice: 'flex h-[34px] items-center text-[13px]',
  answer: 'grid h-[34px] grid-cols-[44px_minmax(0,1fr)] items-center gap-x-3 text-[13px]',
};

/** The verb's grammar under the field: each slot as a chip, the one being typed in the signal colour. */
function GrammarLine({ parsed }: { parsed: Parsed }) {
  const slot: Slot | undefined = parsed.slots[parsed.current];
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-2 border-y border-line bg-bg px-4 py-2 font-mono text-[12px] text-faint">
      <span>{parsed.verb}</span>
      {parsed.slots.map((each, index) => (
        <span key={index} className="contents">
          {each.arrow && <span>→</span>}
          <span className={cx('rounded-[3px] border px-1.5 py-px', index === parsed.current ? 'border-signal text-signal-fg' : 'border-strong')}>{each.label}</span>
        </span>
      ))}
      {slot && (
        <span className="ml-auto font-sans">
          Step {parsed.current + 1} of {parsed.slots.length}: {slot.question}
        </span>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- the bar

/**
 * The command bar: one line that names a verb and what it applies to, with the list
 * under it showing what can go there. Mounted while it is open, so it starts empty each
 * time; `lib/command.ts` says what a line means and `features/commands.ts` does it.
 */
export function CommandBar() {
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  const focusedId = useUi((s) => s.focusedId);
  const focused = useFlows((s) => (focusedId === null ? undefined : s.byId.get(focusedId)));
  const total = useFlows((s) => s.order.length);
  const live = useLiveStates();

  /** The whole line, verb included, with arrows as the parser writes them. */
  const [input, setInput] = useState('');
  const [highlight, setHighlight] = useState(0);
  /** Whether ↑ or ↓ chose the highlighted row. Until then Enter takes the line as typed. */
  const [moved, setMoved] = useState(false);
  /** The suggestion the URL in the line came from: it stands for one method. */
  const [picked, setPicked] = useState<{ pattern: string; method: string } | null>(null);
  const field = useRef<HTMLInputElement>(null);
  /** Where the caret goes once the line has been rewritten under it, counted from the end: what changes lies before it. */
  const caretFromEnd = useRef<number | null>(null);

  const parsed = useMemo(() => parseCommand(input), [input]);
  const verb = parsed.verb;
  // The verb becomes a tag once a space follows it; until then its word is still being typed.
  const tagged = verb !== null && input.length > verb.length && input[verb.length] === ' ';
  const shown = tagged ? input.slice(verb.length + 1) : input;
  const slot: Slot | undefined = tagged ? parsed.slots[parsed.current] : undefined;
  const urlSlot = tagged ? parsed.slots.find((each) => each.kind === 'url') : undefined;
  const method = picked && urlSlot?.value === picked.pattern && picked.method !== 'ANY' ? picked.method : undefined;
  const next = useMemo(() => (tagged ? nextStep(input) : null), [tagged, input]);

  // Traffic keeps arriving while the bar is open; what it suggests need not follow every batch.
  const version = useSteady(
    useFlows((s) => s.version),
    1000,
  );
  const flows = useMemo(() => {
    const { byId, order } = useFlows.getState();
    return order.map((id) => byId.get(id)).filter((flow): flow is FlowSummary => flow !== undefined);
    // `version` stands in for the mutable store contents.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [version]);

  const typedUrl = slot?.kind === 'url' ? slot.value : null;
  const suggestions = useMemo(() => (typedUrl === null ? [] : suggestUrls(flows, typedUrl)), [flows, typedUrl]);
  /** The suggestion Tab would accept, while a URL is being typed: the footer counts for it, not for the half-typed text. */
  const [offered, setOffered] = useState<UrlSuggestion | null>(null);
  const counted = slot?.kind === 'url' && offered ? { pattern: offered.pattern, method: offered.method } : urlSlot?.value ? { pattern: storedPattern(urlSlot.value), method } : null;
  const matching = useMemo(() => {
    if (!verb || !WOULD[verb] || !counted) return null;
    return `${countMatching(flows, counted.pattern, counted.method)} of ${plural(flows.length, 'flow')} ${WOULD[verb]}`;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [verb, counted?.pattern, counted?.method, flows]);

  const close = () => setCommandOpen(false);
  const run = (command: Command) => {
    close();
    void runCommand(command, method ? { method } : {});
  };
  const onFlow = (act: (flow: FlowSummary) => unknown) => () => {
    close();
    if (focused) void act(focused);
  };

  /**
   * Takes a new line: arrows are rewritten as the parser shows them, and the list starts
   * over. The caret is left `fromEnd` characters before the end of the line.
   */
  const change = (line: string, fromEnd = 0) => {
    const typed = line.replace(/^\s+/, '');
    const text = parseCommand(typed).text;
    // Only the arrows are taken from the parser; a space just typed at the end is the user's.
    setInput(text.trimEnd() === typed.trimEnd() ? typed : text);
    setHighlight(0);
    setMoved(false);
    caretFromEnd.current = fromEnd;
  };
  /** Puts a value into a slot and leaves the caret at the end of the line. */
  const fill = (index: number, value: string) => change(withSlotValue(input, index, value));

  useLayoutEffect(() => {
    if (caretFromEnd.current === null || !field.current) return;
    const at = Math.max(0, field.current.value.length - caretFromEnd.current);
    field.current.setSelectionRange(at, at);
    caretFromEnd.current = null;
  }, [input]);

  // Focus goes to the field, and back to where it was when the bar closes.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    field.current?.focus();
    return () => {
      if (before?.isConnected) before.focus();
    };
  }, []);

  // ---- the list for the line as it stands

  const sections: Section[] = [];
  /** Lines that only tell what comes next, drawn under the list. */
  let preview: Extract<Row, { kind: 'answer' }>[] = [];
  if (!tagged) {
    if (input === '' && focused) {
      sections.push({
        caption: `ON #${focused.id} · ${focused.method} ${focused.host}${focused.path.split('?')[0]}`,
        rows: [
          { kind: 'flow', verb: 'mock', does: 'Save this answer to a file and reply with it from now on', keys: '⌥S', run: onFlow(mockFromFlow) },
          { kind: 'flow', verb: 'redirect', does: `Send ${focused.host} somewhere else`, keys: '⌥R', run: onFlow(redirectFromFlow) },
          { kind: 'flow', verb: 'script', does: 'Change it with JavaScript', keys: '⌥W', run: onFlow(scriptFromFlow) },
          { kind: 'flow', verb: 'diff', does: 'Compare this body with another flow', keys: '⌥D', run: onFlow(diffWith) },
        ],
      });
    }
    // A verb typed in full, with no space yet, is no longer "matching": it is the one row.
    const verbs = verb ? VERBS.filter((info) => info.verb === verb) : matchingVerbs(input);
    if (verbs.length > 0) sections.push({ caption: 'VERBS', rows: verbs.map((info) => ({ kind: 'verb', info })) });
    else if (parsed.command?.kind === 'jump') sections.push({ rows: [{ kind: 'enter', text: `jump to flow #${parsed.command.id}`, command: parsed.command }] });
    else if (parsed.command?.kind === 'find') sections.push({ rows: [{ kind: 'enter', text: `find “${parsed.command.text}” in every flow`, command: parsed.command }] });
  } else if (slot) {
    const answers = verb === 'mock' && urlSlot ? ANSWERS : [];
    if (slot.kind === 'url') {
      if (suggestions.length > 0) sections.push({ caption: 'FROM CAPTURED FLOWS', rows: suggestions.map((suggestion) => ({ kind: 'url', suggestion })) });
      preview = answers;
    } else if (slot.kind === 'path' && answers.length > 0) {
      sections.push({ caption: 'THEN ANSWER WITH', rows: answers });
    }
    const typed = slot.value.toLowerCase();
    const words = slot.choices.filter((word) => word.toLowerCase().startsWith(typed) && word.toLowerCase() !== typed);
    if (words.length > 0) sections.push({ rows: words.map((word) => ({ kind: 'choice', word })) });
  }
  const rows = sections.flatMap((section) => section.rows);
  const active = rows.length === 0 ? -1 : Math.min(highlight, rows.length - 1);
  const activeRow = rows[active];
  const offer = activeRow?.kind === 'url' ? activeRow.suggestion : null;
  useEffect(() => {
    setOffered((now) => (now?.pattern === offer?.pattern && now?.method === offer?.method ? now : offer));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [offer?.pattern, offer?.method]);

  // ---- acting on a row

  /** Whether a verb can run as it stands, or has a slot that must be filled first. */
  const needsMore = (info: VerbInfo) => parseCommand(info.verb).slots.some((each) => !each.optional);

  /** A mock's answer: the captured one runs the line without a path; the others ask for the path first. */
  const answerWith = async (source: 'captured' | 'file' | 'folder') => {
    if (source === 'captured') {
      const command = urlSlot ? parseCommand(`mock ${urlSlot.value}`).command : null;
      if (command) run(command);
      return;
    }
    const backend = await getBackend();
    const path = source === 'file' ? await backend.pickFile() : await backend.pickDirectory();
    if (path !== null) fill(parsed.current, path);
    field.current?.focus();
  };

  /** Tab, or a click: the row goes into the line, or runs when it is a thing to do. */
  const accept = (row: Row) => {
    switch (row.kind) {
      case 'flow':
        return row.run();
      case 'verb':
        return change(`${row.info.verb} `);
      case 'enter':
        return run(row.command);
      case 'url':
        setPicked({ pattern: row.suggestion.pattern, method: row.suggestion.method });
        return fill(parsed.current, row.suggestion.pattern);
      case 'choice':
        return fill(parsed.current, row.word);
      case 'answer':
        return void answerWith(row.source);
    }
  };

  /** Enter on a row: as `accept`, but a verb that needs nothing more runs, and so does a word that completes the line. */
  const enterRow = (row: Row) => {
    if (row.kind === 'verb' && !needsMore(row.info)) {
      const command = parseCommand(row.info.verb).command;
      if (command) return run(command);
    }
    if (row.kind === 'choice' && parsed.current === parsed.slots.length - 1) {
      const command = parseCommand(withSlotValue(input, parsed.current, row.word)).command;
      if (command) return run(command);
    }
    accept(row);
  };

  const enter = () => {
    const row = rows[active];
    if (!tagged) {
      // A verb typed in full that is a whole command by itself runs: `diff` opens Diff. Tab is how to go on to its slots.
      if (verb !== null && parsed.command) return run(parsed.command);
      // Otherwise the highlighted row is what Enter means.
      return row ? enterRow(row) : parsed.command ? run(parsed.command) : undefined;
    }
    // After it, the line as typed comes first, unless a row was chosen with the arrows.
    if (row && moved) return enterRow(row);
    if (next !== null) return change(next);
    if (parsed.command) return run(parsed.command);
    if (row) enterRow(row);
  };

  const tab = () => {
    const row = rows[active];
    if (row) return accept(row);
    const completed = completeWord(input);
    if (completed !== null) change(completed);
  };

  const move = (delta: 1 | -1) => {
    if (rows.length === 0) return;
    const to = (active + delta + rows.length) % rows.length;
    setHighlight(to);
    setMoved(true);
    requestAnimationFrame(() => document.getElementById(rowId(to))?.scrollIntoView({ block: 'nearest' }));
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      // One step back: an empty line closes the bar. The window's own Escape must not also leave the view.
      e.preventDefault();
      e.stopPropagation();
      if (input) change('');
      else close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      move(e.key === 'ArrowDown' ? 1 : -1);
    } else if (e.key === 'Tab' && !e.shiftKey) {
      e.preventDefault();
      tab();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      enter();
    } else if (e.key === 'Backspace' && tagged && shown === '' && verb) {
      // Nothing left after the verb: the tag turns back into its word, to be edited.
      e.preventDefault();
      change(input.slice(0, verb.length));
    }
  };

  const fillsIn = rows.some((row) => row.kind === 'url' || row.kind === 'choice');
  let position = 0;

  return (
    <div className="fixed inset-0 z-40 bg-scrim" onMouseDown={close}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Command bar"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={onKeyDown}
        className="absolute top-2 left-1/2 flex max-h-[calc(100vh-80px)] w-[min(760px,calc(100%-24px))] -translate-x-1/2 flex-col overflow-hidden rounded-[10px] border border-signal bg-menu shadow-drop"
      >
        <div className={cx('flex h-[50px] shrink-0 items-center gap-2.5 px-4 font-mono text-[14px]', !(tagged && parsed.slots.length > 0) && 'border-b border-line')}>
          <span className="font-semibold text-signal-fg">›</span>
          {tagged && <Tag size={14}>{verb}</Tag>}
          <input
            ref={field}
            role="combobox"
            aria-label="Command"
            aria-expanded={rows.length > 0}
            aria-controls={LIST_ID}
            aria-activedescendant={active >= 0 ? rowId(active) : undefined}
            aria-autocomplete="list"
            value={shown}
            onChange={(e) => {
              const at = e.target.selectionStart ?? e.target.value.length;
              const line = tagged && verb ? `${input.slice(0, verb.length)} ${e.target.value}` : e.target.value;
              change(line, e.target.value.length - at);
            }}
            placeholder={tagged ? '' : `Type a verb, or search ${plural(total, 'flow')}`}
            spellCheck={false}
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="off"
            className="min-w-0 flex-1 bg-transparent text-fg caret-signal placeholder:text-faint focus:outline-none"
          />
          <Kbd>esc</Kbd>
        </div>

        {tagged && parsed.slots.length > 0 && <GrammarLine parsed={parsed} />}

        <div id={LIST_ID} role="listbox" aria-label="What can go here" className="min-h-0 flex-1 overflow-y-auto">
          {sections.map((section, at) => (
            <div key={at} role="presentation" className={cx(at > 0 && 'mt-2 border-t border-line pt-0.5', !section.caption && 'pt-1')}>
              {section.caption && <SectionCaption>{section.caption}</SectionCaption>}
              {section.rows.map((row) => {
                const index = position++;
                return (
                  <RowButton key={index} index={index} active={index === active} onPick={() => accept(row)} onPoint={() => index !== active && setHighlight(index)} className={ROW_GRID[row.kind]}>
                    <RowContent row={row} active={index === active} live={live} />
                  </RowButton>
                );
              })}
            </div>
          ))}
          {preview.length > 0 && (
            <div role="presentation" className={cx(sections.length > 0 && 'mt-2 border-t border-line pt-0.5')}>
              <SectionCaption>THEN ANSWER WITH</SectionCaption>
              {preview.map((row) => (
                <div key={row.source} className={cx(ROW_GRID.answer, 'px-4 text-muted')}>
                  <RowContent row={row} active={false} live={live} />
                </div>
              ))}
            </div>
          )}
        </div>

        <div className={cx('flex shrink-0 flex-wrap gap-x-[18px] gap-y-1.5 border-t border-line bg-bg px-4 py-2.5 font-mono text-[11px] text-faint', (rows.length > 0 || preview.length > 0) && 'mt-2')}>
          {tagged ? (
            <>
              {fillsIn && <span>tab accept</span>}
              {next !== null ? <span>↵ next step</span> : (parsed.command || rows.length > 0) && <span>↵ run</span>}
              {parsed.problem ? (
                <span role="status" className="ml-auto text-err">
                  {parsed.problem}
                </span>
              ) : (
                matching && (
                  <span role="status" className="ml-auto text-signal-fg">
                    {matching}
                  </span>
                )
              )}
            </>
          ) : (
            <>
              <span>↑↓ move</span>
              <span>tab complete</span>
              <span>↵ run</span>
              <span className="ml-auto">a number jumps to that flow, anything else searches</span>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
