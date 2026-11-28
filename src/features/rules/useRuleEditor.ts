import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { newId } from '../../lib/format';
import type { Rules } from '../../lib/types';
import { useApp } from '../../store/app';
import { useUi, type RuleToolView, type ToolDraft, type ToolRequest } from '../../store/ui';
import { hasName } from '../tools';

export interface RuleBase {
  id: string;
  name: string;
  enabled: boolean;
}

/** Where a tool's rules live in the saved rules, and how a new one starts. Defined once per tool, outside its component. */
export interface RuleToolSpec<T extends RuleBase> {
  tool: RuleToolView;
  list(rules: Rules): T[];
  withList(rules: Rules, list: T[]): Rules;
  /** The tool's own switch: off, none of its rules applies. */
  enabled(rules: Rules): boolean;
  withEnabled(rules: Rules, enabled: boolean): Rules;
  create(): T;
}

export interface RuleEditorOptions<T extends RuleBase> {
  /** Why the draft cannot be saved as it is, in a sentence for a toast; null when it can. */
  validate?(draft: T): string | null;
  /** Something beyond the rule is being edited (a mock's file) and differs from what is saved. */
  extraDirty?: boolean;
  /**
   * Runs before the rule is saved and resolves to the rule to save: a mock writes its
   * file here and takes the path. A rejection stops the save and is shown in a toast.
   */
  prepare?(draft: T): Promise<T>;
  /**
   * The editor now shows another rule, or the same one as saved: one was selected, a new
   * one started, edits were discarded. `request` is what a flow action came with, when
   * that is where the new rule is from. The place to reset whatever `extraDirty` covers.
   */
  onShow?(rule: T | null, request: ToolDraft | null): void;
  /** The rule was saved. */
  onSaved?(rule: T): void;
  /** The screen was asked to show something (`openToolView`), after the rule it names is shown: for what the request says beyond the rule. */
  onRequest?(request: ToolRequest): void;
}

export interface RuleEditor<T extends RuleBase> {
  spec: RuleToolSpec<T>;
  /** The tool's rules as saved. */
  rules: T[];
  toolEnabled: boolean;
  setToolEnabled(enabled: boolean): void;
  /** The rule being edited, with its unsaved edits; null when the tool has no rule and none was started. */
  draft: T | null;
  /** The draft has never been saved. */
  isNew: boolean;
  /** The draft, or what `extraDirty` covers, differs from what is saved. */
  dirty: boolean;
  /** Changes fields of the draft. Nothing is saved. */
  edit(patch: Partial<T>): void;
  /** Shows another rule. With unsaved edits, asks first (see `pending`). */
  select(id: string): void;
  /** Starts a new rule. With unsaved edits, asks first. */
  create(): void;
  /** Saves a copy of the rule right after it and shows the copy. */
  duplicate(): void;
  /** Deletes the rule at once; a new one is just dropped. */
  remove(): void;
  /** A rule's own switch, from the list: applies at once, also with other edits unsaved. */
  toggle(id: string, enabled: boolean): void;
  /** Saves the draft. Resolves to whether it worked; a failure has been said in a toast. */
  save(): Promise<boolean>;
  /** Puts the draft back as it is saved; a new rule is dropped. */
  discard(): void;
  /** Something is waiting for the unsaved edits to be settled: show Save, Discard, Stay. */
  pending: boolean;
  resolve(choice: 'save' | 'discard' | 'stay'): void;
}

/** The switch in the list applies by itself, so it is no unsaved edit. */
function sameButSwitch<T extends RuleBase>(a: T, b: T): boolean {
  return JSON.stringify({ ...a, enabled: true }) === JSON.stringify({ ...b, enabled: true });
}

/**
 * The state behind a rule tool's screen: which rule is shown, its draft, and what
 * saving, discarding and leaving do. Edits stay in the draft until Save; the switches in
 * the list apply at once.
 */
export function useRuleEditor<T extends RuleBase>(spec: RuleToolSpec<T>, options: RuleEditorOptions<T> = {}): RuleEditor<T> {
  const allRules = useApp((s) => s.rules);
  const rules = useMemo(() => (allRules ? spec.list(allRules) : []), [allRules, spec]);
  const toolEnabled = allRules ? spec.enabled(allRules) : true;
  const request = useUi((s) => s.toolRequest);

  const [draft, setDraft] = useState<T | null>(null);
  const [isNew, setIsNew] = useState(false);
  const [waiting, setWaiting] = useState<(() => void) | null>(null);
  /** Whether a first rule has been shown: the screen opens on the remembered rule, or the first. */
  const opened = useRef(false);

  // Callbacks of this render, for the functions below that outlive it.
  const latest = useRef(options);
  latest.current = options;

  const saved = draft && !isNew ? (rules.find((rule) => rule.id === draft.id) ?? null) : null;
  const dirty = draft !== null && (isNew || saved === null || !sameButSwitch(draft, saved) || options.extraDirty === true);
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  /** Shows a rule as it is saved, or a new one, or nothing. Asks nothing. */
  const show = useCallback(
    (rule: T | null, fresh: boolean, from: ToolDraft | null = null) => {
      setDraft(rule);
      setIsNew(rule !== null && fresh);
      setWaiting(null);
      latest.current.onShow?.(rule, from);
    },
    [],
  );

  /** Runs `act` now, or once the unsaved edits are settled. */
  const guarded = useCallback((act: () => void) => {
    if (dirtyRef.current) setWaiting(() => act);
    else act();
  }, []);

  // What the screen was asked to show as it opened, or while it is open. Whoever asked
  // went through the store's leave guard, so unsaved edits are already settled.
  useEffect(() => {
    if (!request || request.tool !== spec.tool || !allRules) return;
    useUi.getState().takeToolRequest();
    if (request.draft && request.draft.tool === spec.tool) {
      show(request.draft.rule as unknown as T, true, request.draft);
    } else if (request.ruleId !== null || !opened.current) {
      // A request that names no rule shows the one from last time; once the screen is open, it keeps the one shown.
      const wanted = request.ruleId ?? useUi.getState().toolSelection[spec.tool];
      show(rules.find((rule) => rule.id === wanted) ?? rules[0] ?? null, false);
    }
    opened.current = true;
    latest.current.onRequest?.(request);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [request, allRules]);

  // With no request: the rule shown last time, or the first.
  useEffect(() => {
    if (opened.current || !allRules || useUi.getState().toolRequest?.tool === spec.tool) return;
    opened.current = true;
    const remembered = useUi.getState().toolSelection[spec.tool];
    show(rules.find((rule) => rule.id === remembered) ?? rules[0] ?? null, false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [allRules]);

  // The saved rule changed under the editor (an agent, or the switch in the list). Without
  // unsaved edits the draft follows; with them, only the switch does.
  const savedJson = saved ? JSON.stringify(saved) : null;
  useEffect(() => {
    if (!draft || isNew) return;
    if (!saved) {
      // Deleted elsewhere. Unsaved edits are kept as a new rule; otherwise move on.
      if (dirtyRef.current) setIsNew(true);
      else show(rules[0] ?? null, false);
    } else if (!dirtyRef.current || sameButSwitch(draft, saved)) {
      if (JSON.stringify(draft) !== savedJson) setDraft(saved);
    } else if (draft.enabled !== saved.enabled) {
      setDraft({ ...draft, enabled: saved.enabled });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [savedJson]);

  // Remembered for the next visit, and for the summary in the command field.
  const shownId = draft && !isNew ? draft.id : null;
  useEffect(() => useUi.getState().selectRule(spec.tool, shownId), [shownId, spec.tool]);

  // While there are unsaved edits, leaving the screen is handed to this one to ask first.
  useEffect(() => {
    if (!dirty) return;
    useUi.getState().setLeaveGuard((proceed) => setWaiting(() => proceed));
    return () => useUi.getState().setLeaveGuard(null);
  }, [dirty]);

  const saveList = useCallback(
    async (change: (list: T[]) => T[]): Promise<T[]> => {
      const current = useApp.getState().rules;
      if (!current) return [];
      // The store, not this render: an agent may have changed the rules meanwhile.
      await useApp.getState().saveRules(spec.withList(current, change(spec.list(current))));
      const after = useApp.getState().rules;
      return after ? spec.list(after) : [];
    },
    [spec],
  );

  const save = useCallback(async (): Promise<boolean> => {
    if (!draft) return false;
    const { showToast } = useUi.getState();
    const problem = latest.current.validate?.(draft) ?? null;
    if (problem) {
      showToast(problem);
      return false;
    }
    let rule = draft;
    try {
      if (latest.current.prepare) rule = await latest.current.prepare(draft);
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error));
      return false;
    }
    const list = await saveList((now) => (now.some((other) => other.id === rule.id) ? now.map((other) => (other.id === rule.id ? { ...rule, enabled: other.enabled } : other)) : [...now, rule]));
    const stored = list.find((other) => other.id === rule.id);
    // A failed save leaves the rules as the engine has them, and the store has said why.
    if (!stored || !sameButSwitch(stored, rule)) return false;
    setDraft(stored);
    setIsNew(false);
    latest.current.onSaved?.(stored);
    return true;
  }, [draft, saveList]);

  const discard = useCallback(() => {
    if (isNew || !saved) show(rules[0] ?? null, false);
    else show(saved, false);
  }, [isNew, saved, rules, show]);

  const resolve = useCallback(
    (choice: 'save' | 'discard' | 'stay') => {
      const act = waiting;
      setWaiting(null);
      if (choice === 'stay' || !act) return;
      if (choice === 'discard') {
        // What was waiting decides what is shown next; when it leaves the screen, nothing needs showing.
        dirtyRef.current = false;
        latest.current.onShow?.(saved, null);
        setDraft(saved);
        setIsNew(false);
        act();
        return;
      }
      void save().then((ok) => {
        if (!ok) return;
        dirtyRef.current = false;
        act();
      });
    },
    [waiting, saved, save],
  );

  return {
    spec,
    rules,
    toolEnabled,
    setToolEnabled: (enabled) => {
      const current = useApp.getState().rules;
      if (current) void useApp.getState().saveRules(spec.withEnabled(current, enabled));
    },
    draft,
    isNew,
    dirty,
    edit: (patch) => setDraft((now) => (now ? { ...now, ...patch } : now)),
    select: (id) => {
      if (id === draft?.id && !isNew) return;
      guarded(() => {
        // Read when it runs: the list may have changed while Save, Discard, Stay was up.
        const now = useApp.getState().rules;
        show((now ? spec.list(now) : []).find((rule) => rule.id === id) ?? null, false);
      });
    },
    create: () => guarded(() => show(spec.create(), true)),
    duplicate: () =>
      guarded(() => {
        if (!saved) return;
        const copy: T = { ...saved, id: newId(), name: hasName(saved.name) ? `${saved.name} copy` : saved.name };
        void saveList((now) => {
          const at = now.findIndex((other) => other.id === saved.id);
          return [...now.slice(0, at + 1), copy, ...now.slice(at + 1)];
        }).then((list) => show(list.find((other) => other.id === copy.id) ?? saved, false));
      }),
    remove: () => {
      if (!draft) return;
      if (isNew || !saved) return show(rules[0] ?? null, false);
      const at = rules.findIndex((other) => other.id === saved.id);
      void saveList((now) => now.filter((other) => other.id !== saved.id)).then((list) => show(list[Math.min(at, list.length - 1)] ?? null, false));
    },
    toggle: (id, enabled) => void saveList((now) => now.map((other) => (other.id === id ? { ...other, enabled } : other))),
    save,
    discard,
    pending: waiting !== null,
    resolve,
  };
}
