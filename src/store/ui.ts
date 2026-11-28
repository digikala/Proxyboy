import { create } from 'zustand';
import { EMPTY_SCOPE, type FilterState, type Scope, type StatusFilter, type TextFilter, type TypeFilter, type ProtocolFilter } from '../lib/filters';
import { PINNED_SORTS, type PinnedSort } from '../lib/pins';
import { applyThemeChoice, currentTheme, currentThemeChoice, onSystemThemeChange, themeBase, type Theme, type ThemeChoice } from '../lib/theme';
import type { TraceLevel, MockRule, RedirectRule, ScriptRule } from '../lib/types';
import { readStored, writeStored } from '../lib/storage';

/** The one modal left: every tool is a view. */
export type DialogState = null | { kind: 'update' };

export type DetailLayout = 'bottom' | 'right' | 'hidden';

/** The tools whose screen is a list of rules with an editor beside it. */
export type RuleToolView = 'mock' | 'redirect' | 'script' | 'expose';

/** What fills the window between the top bar and the status bar: capture (the home view), or a tool. */
export type View = 'capture' | 'trace' | 'diff' | 'connect' | RuleToolView;

/** A part of the Connect screen that can be scrolled to and brought into focus. */
export type ConnectPart = 'mac' | 'android' | 'ios' | 'agents' | 'settings' | 'skip';

/** A rule that is not saved yet, handed to its tool's screen to be edited: what a flow action makes. */
export type ToolDraft =
  | { tool: 'mock'; rule: MockRule; /** What the mock's file will hold. */ content: string }
  | { tool: 'redirect'; rule: RedirectRule }
  | { tool: 'script'; rule: ScriptRule };

/** What a tool's screen is asked to show: one of its rules, or a new one. `seq` tells two requests apart. */
export interface ToolRequest {
  tool: RuleToolView;
  ruleId: string | null;
  draft: ToolDraft | null;
  /** Exposed ports only: bring the pair panel into focus, for this local port when one is named. */
  pair: { port: number | null } | null;
  seq: number;
}

export interface TraceFilter {
  /** Rows must contain this text: a trace line's message, tag or data, or a request's URL. */
  text: string;
  /** Trace levels to show; empty shows all. */
  levels: TraceLevel[];
  /** Tags to show; empty shows all. */
  tags: string[];
  showRequests: boolean;
}

const PINNED_KEY = 'pinnedHosts';
const PINNED_SORT_KEY = 'pinnedSort';
const PINNED_ORDER_KEY = 'pinnedOrder';

export function loadPinned(): Set<string> {
  try {
    return new Set(JSON.parse(readStored(PINNED_KEY) ?? '[]') as string[]);
  } catch {
    return new Set();
  }
}

export function loadPinnedOrder(): string[] {
  try {
    const saved: unknown = JSON.parse(readStored(PINNED_ORDER_KEY) ?? '[]');
    return Array.isArray(saved) ? saved.filter((host): host is string => typeof host === 'string') : [];
  } catch {
    return [];
  }
}

/** Pins are a convenience; when one of these cannot be saved it still applies until the app quits. */
function save(key: string, value: string): void {
  writeStored(key, value);
}

export function loadPinnedSort(): PinnedSort {
  try {
    const saved = readStored(PINNED_SORT_KEY) as PinnedSort | null;
    return saved && PINNED_SORTS.includes(saved) ? saved : 'name';
  } catch {
    return 'name';
  }
}

interface UiState {
  /** What is painted now. */
  theme: Theme;
  /** What was chosen: one of the themes, or follow macOS. */
  themeChoice: ThemeChoice;
  view: View;
  traceFilter: TraceFilter;
  filter: FilterState;
  /** Whether the find row is open. While closed its text filter does not apply; the text is kept. */
  findOpen: boolean;
  selected: ReadonlySet<number>;
  /** Row shown in the inspector and used as the anchor for shift-selection. */
  focusedId: number | null;
  /** Keep the newest flow selected as traffic arrives. */
  follow: boolean;
  /** Kept in the order the hosts were pinned, oldest first. */
  pinnedHosts: ReadonlySet<string>;
  pinnedSort: PinnedSort;
  /** The pinned hosts as last arranged by dragging; used while `pinnedSort` is 'manual'. */
  pinnedOrder: readonly string[];
  sourcesVisible: boolean;
  detailLayout: DetailLayout;
  /** The detail panel was closed with its button. It stays out of the way until a row is chosen. */
  detailClosed: boolean;
  dialog: DialogState;
  /** Waiting for its tool's screen to take it; see `openToolView`. */
  toolRequest: ToolRequest | null;
  /** The rule selected on each tool's screen, remembered while another view is shown. */
  toolSelection: Record<RuleToolView, string | null>;
  /** The part of Connect to bring into view; `seq` tells two requests for the same part apart. */
  connectFocus: { part: ConnectPart | null; seq: number };
  /**
   * Set by a screen while it holds unsaved edits. Anything that would leave the screen
   * is handed to it instead of happening; the screen asks, then calls it or drops it.
   */
  leaveGuard: ((proceed: () => void) => void) | null;
  /** Whether the command bar is open. */
  commandOpen: boolean;
  toast: string | null;
  /** Ids matching the full-text filter, from the engine. Null when that filter is off or not answered yet. */
  deepMatches: ReadonlySet<number> | null;
  deepSearching: boolean;

  /** Goes to a view. Like everything that leaves a screen, it waits for unsaved edits to be settled. */
  setView(view: View): void;
  /** Opens a rule tool's screen at one of its rules, or with a new rule to edit. */
  openToolView(tool: RuleToolView, target?: { ruleId?: string | null; draft?: ToolDraft; pair?: { port: number | null } }): void;
  /** Opens Connect, scrolled to one of its parts when given. */
  openConnect(part?: ConnectPart): void;
  /** Called by the screen once it has acted on `toolRequest`. */
  takeToolRequest(): void;
  selectRule(tool: RuleToolView, ruleId: string | null): void;
  setLeaveGuard(guard: ((proceed: () => void) => void) | null): void;
  setTraceFilter(patch: Partial<TraceFilter>): void;
  setProtocol(protocol: ProtocolFilter): void;
  toggleType(type: TypeFilter): void;
  toggleStatus(status: StatusFilter): void;
  setTextFilter(patch: Partial<TextFilter>): void;
  setFindOpen(open: boolean): void;
  /** Closes the find row and drops the protocol, type and status filters with it. */
  closeFind(): void;
  setScope(scope: Scope): void;
  /** Chosen by hand, a row brings a closed detail panel back; following the newest flow does not. */
  select(ids: Iterable<number>, focusedId: number | null): void;
  setFollow(on: boolean): void;
  /** Shows one flow in capture: every scope and filter that could hide it is dropped. */
  openFlow(id: number): void;
  togglePinned(host: string): void;
  setPinnedSort(sort: PinnedSort): void;
  /** Takes an order arranged by dragging and switches the sort to it. */
  arrangePinned(order: string[]): void;
  toggleSources(): void;
  setDetailLayout(layout: DetailLayout): void;
  /** Puts the detail panel away until a row is chosen again. */
  closeDetail(): void;
  openDialog(dialog: DialogState): void;
  setCommandOpen(open: boolean): void;
  showToast(message: string): void;
  setDeepSearch(matches: ReadonlySet<number> | null, searching: boolean): void;
  setTheme(choice: ThemeChoice): void;
  toggleTheme(): void;
}

/** The text filter as it currently applies: switched off while its row is hidden. */
export function activeTextFilter(state: Pick<UiState, 'filter' | 'findOpen'>): TextFilter {
  const text = state.filter.text;
  return state.findOpen || !text.enabled ? text : { ...text, enabled: false };
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;
let toolRequestSeq = 0;

export const useUi = create<UiState>((set, get) => {
  /** Runs what would leave the current screen, unless the screen has unsaved edits: then it decides. */
  const leaving = (act: () => void) => {
    const guard = get().leaveGuard;
    if (guard) guard(act);
    else act();
  };
  return {
  theme: currentTheme(),
  themeChoice: currentThemeChoice(),
  view: 'capture',
  traceFilter: { text: '', levels: [], tags: [], showRequests: true },
  filter: {
    protocol: 'all',
    types: [],
    statuses: [],
    text: { enabled: true, field: 'url', op: 'contains', text: '' },
    scope: EMPTY_SCOPE,
  },
  findOpen: false,
  selected: new Set(),
  focusedId: null,
  follow: false,
  pinnedHosts: loadPinned(),
  pinnedSort: loadPinnedSort(),
  pinnedOrder: loadPinnedOrder(),
  sourcesVisible: true,
  detailLayout: 'right',
  detailClosed: false,
  dialog: null,
  toolRequest: null,
  toolSelection: { mock: null, redirect: null, script: null, expose: null },
  connectFocus: { part: null, seq: 0 },
  leaveGuard: null,
  commandOpen: false,
  toast: null,
  deepMatches: null,
  deepSearching: false,

  setView(view) {
    if (view !== get().view) leaving(() => set({ view }));
  },
  openToolView: (tool, target = {}) => leaving(() => set({ view: tool, toolRequest: { tool, ruleId: target.ruleId ?? null, draft: target.draft ?? null, pair: target.pair ?? null, seq: ++toolRequestSeq } })),
  openConnect: (part) => leaving(() => set({ view: 'connect', connectFocus: { part: part ?? null, seq: get().connectFocus.seq + 1 } })),
  takeToolRequest: () => set({ toolRequest: null }),
  selectRule: (tool, ruleId) => {
    if (get().toolSelection[tool] !== ruleId) set({ toolSelection: { ...get().toolSelection, [tool]: ruleId } });
  },
  setLeaveGuard: (leaveGuard) => set({ leaveGuard }),
  setTraceFilter: (patch) => set({ traceFilter: { ...get().traceFilter, ...patch } }),
  setProtocol: (protocol) => set({ filter: { ...get().filter, protocol, types: protocol === 'all' ? [] : get().filter.types, statuses: protocol === 'all' ? [] : get().filter.statuses } }),
  toggleType(type) {
    const { filter } = get();
    const types = filter.types.includes(type) ? filter.types.filter((t) => t !== type) : [...filter.types, type];
    set({ filter: { ...filter, types } });
  },
  toggleStatus(status) {
    const { filter } = get();
    const statuses = filter.statuses.includes(status) ? filter.statuses.filter((s) => s !== status) : [...filter.statuses, status];
    set({ filter: { ...filter, statuses } });
  },
  setTextFilter: (patch) => set({ filter: { ...get().filter, text: { ...get().filter.text, ...patch } } }),
  setFindOpen: (findOpen) => set({ findOpen }),
  closeFind: () => set({ findOpen: false, filter: { ...get().filter, protocol: 'all', types: [], statuses: [] } }),
  // A scope narrows the flow table, so choosing one goes there.
  setScope: (scope) => leaving(() => set({ view: 'capture', filter: { ...get().filter, scope } })),
  select(ids, focusedId) {
    // While following, every new flow is selected: that must not reopen a panel the user closed.
    const reopen = focusedId !== null && !get().follow;
    set({ selected: new Set(ids), focusedId, ...(reopen ? { detailClosed: false } : null) });
  },
  setFollow: (follow) => set({ follow }),
  openFlow: (id) =>
    leaving(() =>
      set({
        view: 'capture',
        follow: false,
        findOpen: false,
        filter: { ...get().filter, protocol: 'all', types: [], statuses: [], scope: EMPTY_SCOPE },
        selected: new Set([id]),
        focusedId: id,
        detailClosed: false,
      }),
    ),
  togglePinned(host) {
    const next = new Set(get().pinnedHosts);
    if (next.delete(host)) {
      // Pinned again later, the host goes to the end instead of back to its old place.
      const pinnedOrder = get().pinnedOrder.filter((other) => other !== host);
      save(PINNED_ORDER_KEY, JSON.stringify(pinnedOrder));
      set({ pinnedOrder });
    } else {
      next.add(host);
    }
    save(PINNED_KEY, JSON.stringify([...next]));
    set({ pinnedHosts: next });
  },
  setPinnedSort(pinnedSort) {
    save(PINNED_SORT_KEY, pinnedSort);
    set({ pinnedSort });
  },
  arrangePinned(pinnedOrder) {
    save(PINNED_ORDER_KEY, JSON.stringify(pinnedOrder));
    save(PINNED_SORT_KEY, 'manual');
    set({ pinnedOrder, pinnedSort: 'manual' });
  },
  toggleSources: () => set({ sourcesVisible: !get().sourcesVisible }),
  setDetailLayout: (detailLayout) => set({ detailLayout }),
  closeDetail: () => set({ detailClosed: true }),
  openDialog: (dialog) => set({ dialog }),
  setCommandOpen: (commandOpen) => set({ commandOpen }),
  setDeepSearch: (deepMatches, deepSearching) => set({ deepMatches, deepSearching }),
  setTheme: (themeChoice) => set({ themeChoice, theme: applyThemeChoice(themeChoice) }),
  toggleTheme: () => get().setTheme(themeBase(get().theme) === 'dark' ? 'light' : 'dark'),
  showToast(message) {
    clearTimeout(toastTimer);
    set({ toast: message });
    toastTimer = setTimeout(() => set({ toast: null }), 2600);
  },
  };
});

onSystemThemeChange(
  () => useUi.getState().themeChoice === 'system',
  (theme) => useUi.setState({ theme }),
);
