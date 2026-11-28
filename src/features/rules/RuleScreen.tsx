import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Button, Kbd, LiveChip, RuleList, RuleRow, cx } from '../../components/ui';
import { StatusBar, type HintSpec } from '../../components/StatusBar';
import { useUi } from '../../store/ui';
import { hasName } from '../tools';
import type { RuleBase, RuleEditor } from './useRuleEditor';
import { useRuleStats } from './useRuleStats';

interface RuleScreenProps<T extends RuleBase> {
  editor: RuleEditor<T>;
  /** The screen's title: "Mocks". */
  title: string;
  /** One line on what the tool does, under the title. */
  description: string;
  /** What one rule is called: "mock", "redirect", "script". */
  noun: string;
  /** The command that makes one, shown when the list is empty: `mock <url> → <file | folder>`. */
  command: string;
  /**
   * A rule's two lines in the list: what it matches, and what it does with it. `state`
   * replaces the count at the right of a rule that is on, where a number says too little
   * (an exposed port that could not open).
   */
  row: (rule: T) => { match: ReactNode; target: ReactNode; state?: ReactNode };
  /** The editor's title for a rule without a name: what it matches. A named rule shows its name before it. */
  heading: (rule: T) => ReactNode;
  /** What the count beside the title counts: "answered", "sent", "runs". */
  counted: string;
  /** Replaces the chip beside the title for a saved rule, where its state is more than on or off. */
  chip?: (rule: T, count: number) => ReactNode;
  /** The left of the status bar: "3 mocks on · 66 flows answered locally". */
  status: ReactNode;
  /** The right rail, beside the editor. */
  rail?: ReactNode;
  /** How wide the rail may get, in pixels; 300 unless said. */
  railWidth?: number;
  /** The editor: the fields of `editor.draft`. Rendered only while there is a draft. */
  children: ReactNode;
}

/** The rule's name as its title. A click turns it into a field; Enter or leaving it keeps the name. */
function Title<T extends RuleBase>({ editor, heading }: { editor: RuleEditor<T>; heading: (rule: T) => ReactNode }) {
  const rule = editor.draft!;
  const [renaming, setRenaming] = useState(false);
  const [text, setText] = useState('');
  const named = hasName(rule.name);

  if (renaming) {
    const keep = () => {
      setRenaming(false);
      // No name is saved as "Untitled", as rules always have been.
      const name = text.trim() || 'Untitled';
      if (name !== rule.name) editor.edit({ name } as Partial<T>);
    };
    return (
      <input
        autoFocus
        aria-label="Name of the rule"
        placeholder="A name, or empty to show what it matches"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onBlur={keep}
        onKeyDown={(e) => {
          if (e.key === 'Enter') keep();
          else if (e.key === 'Escape') {
            e.stopPropagation();
            setRenaming(false);
          }
        }}
        spellCheck={false}
        autoComplete="off"
        className="h-[30px] min-w-0 flex-[1_1_320px] rounded-[5px] border border-wire bg-field px-2.5 font-mono text-[15px] text-fg placeholder:text-[12px] placeholder:text-faint focus:outline-none"
      />
    );
  }
  return (
    <h2 className="min-w-0 flex-[1_1_320px] font-mono text-[17px] font-medium [overflow-wrap:anywhere]">
      <button
        type="button"
        title="Click to name this rule"
        onClick={() => {
          setText(named ? rule.name : '');
          setRenaming(true);
        }}
        className="text-left hover:underline hover:decoration-strong hover:underline-offset-4"
      >
        {named && (
          <>
            {rule.name.trim()} <span className="text-muted">on</span>{' '}
          </>
        )}
        {heading(rule)}
      </button>
    </h2>
  );
}

/** One bar, when something is waiting for the unsaved edits to be settled. */
export function UnsavedBar({ noun, onChoice }: { noun: string; onChoice: (choice: 'save' | 'discard' | 'stay') => void }) {
  const save = useRef<HTMLButtonElement>(null);
  useEffect(() => save.current?.focus(), []);
  return (
    <div role="alertdialog" aria-label="Unsaved edits" className="flex flex-wrap items-center gap-2 rounded-lg border border-warn/45 bg-panel px-3 py-2 text-[12px]">
      <span className="min-w-0 flex-1 basis-[200px]">This {noun} has unsaved edits.</span>
      <Button ref={save} size="sm" onClick={() => onChoice('save')}>
        Save
      </Button>
      <Button size="sm" variant="ghost" onClick={() => onChoice('discard')}>
        Discard
      </Button>
      <Button size="sm" variant="ghost" onClick={() => onChoice('stay')}>
        Stay
      </Button>
    </div>
  );
}

/**
 * The frame the rule tools share: the list of rules on the left, and for the rule that
 * is selected its title, state and actions over the editor, with a rail beside it.
 * `useRuleEditor` holds the state; the tool's own screen supplies the editor's fields.
 */
export function RuleScreen<T extends RuleBase>({ editor, title, description, noun, command, row, heading, counted, chip, status, rail, railWidth = 300, children }: RuleScreenProps<T>) {
  const stats = useRuleStats();
  const setView = useUi((s) => s.setView);
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  const { draft, isNew, dirty } = editor;

  // ⌘N and ⌘S, wherever the focus is on this screen. A code editor takes ⌘S itself and
  // saves through its `onSaveRequest`; the event still arrives here, already handled.
  const keys = useRef(editor);
  keys.current = editor;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !(e.metaKey || e.ctrlKey) || e.altKey || useUi.getState().dialog !== null || useUi.getState().commandOpen) return;
      if (e.key === 's') {
        e.preventDefault();
        if (keys.current.dirty) void keys.current.save();
      } else if (e.key === 'n') {
        e.preventDefault();
        keys.current.create();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const stat = draft ? stats(draft.id) : null;
  const on = draft !== null && draft.enabled && editor.toolEnabled;
  const hints: HintSpec[] = [
    { keys: '⌘K', does: 'command', onClick: () => setCommandOpen(true) },
    { keys: '⌘N', does: 'new', onClick: editor.create },
    { keys: '⌘S', does: 'save', onClick: () => void editor.save() },
    { keys: 'esc', does: 'capture', onClick: () => setView('capture') },
  ];

  return (
    <>
      <div className="flex min-h-0 flex-1">
        <RuleList title={title} description={description} enabled={editor.toolEnabled} onEnabledChange={editor.setToolEnabled} onNew={editor.create}>
          {isNew && draft && (
            <div className="border-t border-line bg-select px-4 py-2.5 font-mono text-[12px]">
              <div className="font-semibold">new {noun}</div>
              <div className="text-faint">not saved yet</div>
            </div>
          )}
          {editor.rules.map((rule) => {
            const lines = row(rule);
            return (
              <RuleRow
                key={rule.id}
                label={`${noun} ${hasName(rule.name) ? rule.name : rule.id}`}
                on={rule.enabled}
                onToggle={(enabled) => editor.toggle(rule.id, enabled)}
                selected={!isNew && draft?.id === rule.id}
                onSelect={() => editor.select(rule.id)}
                match={lines.match}
                target={lines.target}
                count={lines.state ?? stats(rule.id).count}
              />
            );
          })}
        </RuleList>

        <main className="flex min-w-0 flex-1 flex-col gap-5 overflow-y-auto px-6 py-5">
          {editor.pending && <UnsavedBar noun={noun} onChoice={editor.resolve} />}
          {draft ? (
            <>
              <div className="flex flex-wrap items-center gap-3">
                <Title key={draft.id} editor={editor} heading={heading} />
                {isNew ? (
                  <span className="rounded-[3px] border border-strong px-2 py-0.5 font-mono text-[11px] text-faint">not saved yet</span>
                ) : chip ? (
                  chip(draft, stat?.count ?? 0)
                ) : on ? (
                  <LiveChip small>
                    on · {stat?.count ?? 0} {counted}
                  </LiveChip>
                ) : (
                  <span className="rounded-[3px] border border-strong px-2 py-0.5 font-mono text-[11px] text-faint">{draft.enabled ? `off: all s are switched off` : 'off'}</span>
                )}
                {!isNew && (
                  <Button variant="ghost" onClick={editor.duplicate}>
                    Duplicate
                  </Button>
                )}
                <Button variant="ghost" onClick={editor.remove}>
                  {isNew ? 'Discard' : 'Delete'}
                </Button>
                {dirty && (
                  <Button onClick={() => void editor.save()} className="gap-[7px]">
                    Save <Kbd bare>⌘S</Kbd>
                  </Button>
                )}
              </div>
              <div className="flex flex-wrap gap-5">
                <div className="flex min-w-0 flex-[999_1_520px] flex-col gap-[18px]">{children}</div>
                {rail && (
                  <section className="flex min-w-0 flex-1 flex-col gap-2" style={{ flexBasis: railWidth - 60, maxWidth: railWidth }}>
                    {rail}
                  </section>
                )}
              </div>
            </>
          ) : (
            <div className="flex flex-1 flex-col items-center justify-center gap-3 text-center text-muted">
              <p className="max-w-[420px]">{description}</p>
              <p className="font-mono text-[12px] text-faint">
                Type <span className="text-fg">{command}</span> in the command bar, or
              </p>
              <Button onClick={editor.create} className={cx('gap-[7px]')}>
                New {noun} <Kbd bare>⌘N</Kbd>
              </Button>
            </div>
          )}
        </main>
      </div>
      <StatusBar hints={hints}>{status}</StatusBar>
    </>
  );
}
