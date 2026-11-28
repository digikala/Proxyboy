import { create } from 'zustand';

export type CompareSideId = 'left' | 'right';

/** Which body of a flow is compared: the answer (response) or the request. */
export type ComparePart = 'response' | 'request';

export interface CompareSide {
  text: string;
  /**
   * Where the text came from: "Response #12 · GET https://…" for a flow (the top bar
   * reads the id from it), a file's path, or empty for typed or pasted text.
   */
  source: string;
}

/** Where a side's text came from, read from its `source`. */
export type SideOrigin = { kind: 'flow'; id: number; part: ComparePart } | { kind: 'file'; path: string } | { kind: 'pasted' };

export interface LoadedSide extends CompareSide {
  /** The text as loaded from its source, to tell when it has been edited since. */
  original: string;
  origin: SideOrigin;
}

const FLOW_SOURCE = /^(Request|Response) #(\d+)\b/;

/** Reads a side's source as `flowActions.diffSide` and the screen write it. */
export function originOf(source: string): SideOrigin {
  const flow = FLOW_SOURCE.exec(source);
  if (flow) return { kind: 'flow', id: Number(flow[2]), part: flow[1] === 'Request' ? 'request' : 'response' };
  return source ? { kind: 'file', path: source } : { kind: 'pasted' };
}

/** The source of a side filled from a flow, in the form `originOf` reads back. */
export function flowSource(part: ComparePart, flow: { id: number; method: string; url: string }): string {
  return `${part === 'request' ? 'Request' : 'Response'} #${flow.id} · ${flow.method} ${flow.url}`;
}

interface CompareState {
  left: LoadedSide;
  right: LoadedSide;
  /** Which body of the flows the sides that come from flows hold. */
  part: ComparePart;
  sortKeys: boolean;
  showUnchanged: boolean;
  /** The two text areas are shown instead of the differences. */
  editing: boolean;

  setText(side: CompareSideId, text: string): void;
  load(side: CompareSideId, value: CompareSide): void;
  loadBoth(left: CompareSide, right: CompareSide): void;
  /** Keeps the side's text but no longer ties it to a flow or file. */
  detach(side: CompareSideId): void;
  swap(): void;
  setPart(part: ComparePart): void;
  setSortKeys(sortKeys: boolean): void;
  setShowUnchanged(showUnchanged: boolean): void;
  setEditing(editing: boolean): void;
}

const EMPTY: LoadedSide = { text: '', source: '', original: '', origin: { kind: 'pasted' } };
const loaded = (side: CompareSide): LoadedSide => ({ ...side, original: side.text, origin: originOf(side.source) });

/** The part of the flows a newly loaded side says it holds, if it comes from one. */
const partOf = (side: LoadedSide, fallback: ComparePart): ComparePart => (side.origin.kind === 'flow' ? side.origin.part : fallback);

/** Diff's inputs. Kept here, not in the screen, so they survive leaving it. */
export const useCompare = create<CompareState>((set, get) => ({
  left: EMPTY,
  right: EMPTY,
  part: 'response',
  sortKeys: false,
  showUnchanged: false,
  editing: false,

  setText: (side, text) => set({ [side]: { ...get()[side], text } }),
  load: (side, value) => {
    const next = loaded(value);
    set({ [side]: next, part: partOf(next, get().part) });
  },
  loadBoth: (left, right) => {
    const l = loaded(left);
    const r = loaded(right);
    // Two flows chosen from capture come with their own differences to look at.
    set({ left: l, right: r, part: partOf(l, partOf(r, get().part)), editing: false });
  },
  detach: (side) => set({ [side]: { ...get()[side], source: '', origin: { kind: 'pasted' } } }),
  swap: () => set({ left: get().right, right: get().left }),
  setPart: (part) => set({ part }),
  setSortKeys: (sortKeys) => set({ sortKeys }),
  setShowUnchanged: (showUnchanged) => set({ showUnchanged }),
  setEditing: (editing) => set({ editing }),
}));
