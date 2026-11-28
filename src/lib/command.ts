// The command bar's language: what a line of input means. Pure: no store, no DOM, so it
// is tested on its own (command.test.ts). Running a command is features/commands.ts.
//
// CONTRACT: the exported names and types of this file are relied on by the command bar
// (components/CommandBar.tsx) and by features/commands.ts. Fill in the bodies; do not
// change a signature without changing its users.

import { THEME_CHOICES, type ThemeChoice } from './theme';
import { IS_WINDOWS, OS } from './platform';

export type Verb =
  | 'capture'
  | 'find'
  | 'mock'
  | 'redirect'
  | 'script'
  | 'expose'
  | 'pair'
  | 'diff'
  | 'trace'
  | 'connect'
  | 'skip'
  | 'delegate'
  | 'settings'
  | 'theme'
  | 'layout'
  | 'sources'
  | 'follow'
  | 'update';

export interface VerbInfo {
  verb: Verb;
  /** As listed in the command bar: `mock <url> → <file | folder>`. */
  syntax: string;
  /** A few words on what it does: "Answer from a local file". */
  does: string;
}

/** Every verb, in the order the command bar lists them. */
export const VERBS: VerbInfo[] = [
  { verb: 'capture', syntax: 'capture pause | resume | clear', does: 'Record traffic' },
  { verb: 'find', syntax: 'find <text>', does: 'Search every header and body' },
  { verb: 'mock', syntax: 'mock <url> → <file | folder>', does: 'Answer from a local file' },
  { verb: 'redirect', syntax: 'redirect <url> → <host>', does: 'Send to another server' },
  { verb: 'script', syntax: 'script <url>', does: 'Change it with JavaScript' },
  { verb: 'expose', syntax: 'expose <port> → <host | any>', does: 'Open a local port onto a host' },
  { verb: 'pair', syntax: 'pair [port]', does: 'Show the QR code for a phone' },
  { verb: 'diff', syntax: 'diff <#a> <#b>', does: 'Compare two JSON bodies' },
  { verb: 'trace', syntax: 'trace [text]', does: 'App log lines between calls' },
  { verb: 'connect', syntax: `connect ${IS_WINDOWS ? 'pc' : 'mac'} | android | ios | agents`, does: 'Certificate and device setup' },
  { verb: 'skip', syntax: 'skip <host>', does: 'Leave a host encrypted' },
  { verb: 'delegate', syntax: 'delegate on | off', does: 'Let AI agents connect' },
  { verb: 'settings', syntax: 'settings', does: 'Open the settings' },
  { verb: 'theme', syntax: 'theme dark | light | system', does: `Dark, light, or as ${OS} has it` },
  { verb: 'layout', syntax: 'layout right | bottom | hidden', does: 'Where the inspector sits' },
  { verb: 'sources', syntax: 'sources', does: 'Show or hide the sources column' },
  { verb: 'follow', syntax: 'follow on | off', does: 'Keep the newest flow selected' },
  { verb: 'update', syntax: 'update', does: 'Check for a new version now' },
];

/** What Enter runs. */
export type Command =
  /** `capture` alone goes to the capture view. */
  | { kind: 'capture'; action: 'show' | 'pause' | 'resume' | 'clear' }
  /** `find <text>`, and any input that is neither a verb nor a number. `find` alone has empty text. */
  | { kind: 'find'; text: string }
  /** A bare number: go to that flow in capture. */
  | { kind: 'jump'; id: number }
  /** No url: open Mocks. A url alone: mock it from the last captured answer. With a path: answer from that file or folder. */
  | { kind: 'mock'; url: string | null; path: string | null }
  /** No url: open Redirects. `to` is what was typed after the arrow: `host`, `host:port` or a whole URL. */
  | { kind: 'redirect'; url: string | null; to: string | null }
  /** No url: open Scripting. */
  | { kind: 'script'; url: string | null }
  /** No port: open Exposed ports. `host` null means any host (`expose 8888 → any`). */
  | { kind: 'expose'; port: number | null; host: string | null; hostPort: number | null }
  | { kind: 'pair'; port: number | null }
  /** Both null: open Diff as it is (or with the two selected flows). */
  | { kind: 'diff'; a: number | null; b: number | null }
  | { kind: 'trace'; text: string }
  | { kind: 'connect'; card: 'mac' | 'android' | 'ios' | 'agents' | null }
  /** No host: open the Skip setting. */
  | { kind: 'skip'; host: string | null }
  | { kind: 'delegate'; on: boolean }
  | { kind: 'settings' }
  | { kind: 'theme'; theme: ThemeChoice }
  | { kind: 'layout'; layout: 'right' | 'bottom' | 'hidden' }
  /** Shows or hides the sources column. */
  | { kind: 'sources' }
  | { kind: 'follow'; on: boolean }
  | { kind: 'update' };

export type SlotKind =
  /** A URL pattern: suggested from captured flows. */
  | 'url'
  /** A file or a folder on this Mac. */
  | 'path'
  /** Where a redirect sends to: host, host:port or a URL. */
  | 'target'
  | 'port'
  | 'host'
  /** A flow by its number, with or without `#`. */
  | 'flow'
  | 'text'
  /** One of a few fixed words (`choices`). */
  | 'choice';

/** One place of a verb's grammar, with what has been typed into it. */
export interface Slot {
  /** As drawn in the grammar line under the field: `url`, `file | folder`, `host | any`, `on | off`. */
  label: string;
  kind: SlotKind;
  /** What has been typed into it, trimmed; empty when nothing yet. */
  value: string;
  /** The fixed words it accepts: all of a `choice` slot, or the one word another slot also takes (`any`). */
  choices: string[];
  optional: boolean;
  /** An arrow stands before this slot in the grammar. */
  arrow: boolean;
  /** What this step asks, for the hint "Step 1 of 2: which requests?". */
  question: string;
}

export interface Parsed {
  /** The input as the field should show it: arrows typed as `->`, `>` or ` to ` become `→`. */
  text: string;
  /** The verb, once its word is complete: typed in full and followed by a space, or the whole input. */
  verb: Verb | null;
  /** `text` after the verb and its space; all of `text` while there is no verb. */
  rest: string;
  /** The verb's grammar; empty without a verb or for a verb that takes nothing. */
  slots: Slot[];
  /** Index in `slots` of the one being typed (where the input ends), or -1. */
  current: number;
  /** What Enter runs, or null while the input is not a whole command. */
  command: Command | null;
  /** Why it is not one, when something typed is wrong ("A port is a number from 1 to 65535"); else null. */
  problem: string | null;
}


// ---- Grammar ----

interface SlotSpec {
  label: string;
  kind: SlotKind;
  choices?: string[];
  optional?: boolean;
  arrow?: boolean;
  question: string;
}

const CAPTURE_ACTIONS = ['pause', 'resume', 'clear'];
const CARDS = ['mac', 'android', 'ios', 'agents'];
const ON_OFF = ['on', 'off'];
const THEMES: ThemeChoice[] = [...THEME_CHOICES];
const LAYOUTS = ['right', 'bottom', 'hidden'];

const choiceSlot = (choices: string[], question: string, optional = false): SlotSpec => ({ label: choices.join(' | '), kind: 'choice', choices, optional, question });

const GRAMMAR: Record<Verb, SlotSpec[]> = {
  capture: [choiceSlot(CAPTURE_ACTIONS, 'what to do?', true)],
  find: [{ label: 'text', kind: 'text', question: 'find what?' }],
  mock: [
    { label: 'url', kind: 'url', question: 'which requests?' },
    { label: 'file | folder', kind: 'path', arrow: true, question: 'answer with what?' },
  ],
  redirect: [
    { label: 'url', kind: 'url', question: 'which requests?' },
    { label: 'host', kind: 'target', arrow: true, question: 'send them where?' },
  ],
  script: [{ label: 'url', kind: 'url', question: 'which requests?' }],
  expose: [
    { label: 'port', kind: 'port', question: 'which local port?' },
    { label: 'host | any', kind: 'host', choices: ['any'], arrow: true, question: 'reach which host?' },
  ],
  pair: [{ label: 'port', kind: 'port', optional: true, question: 'which port?' }],
  diff: [
    { label: '#a', kind: 'flow', question: 'which flow first?' },
    { label: '#b', kind: 'flow', question: 'compared with which?' },
  ],
  trace: [{ label: 'text', kind: 'text', optional: true, question: 'which lines?' }],
  connect: [choiceSlot(CARDS, 'which device?', true)],
  skip: [{ label: 'host', kind: 'host', optional: true, question: 'which host?' }],
  delegate: [choiceSlot(ON_OFF, 'let agents connect?')],
  settings: [],
  theme: [choiceSlot(THEMES, 'which theme?')],
  layout: [choiceSlot(LAYOUTS, 'where to?')],
  sources: [],
  follow: [choiceSlot(ON_OFF, 'keep following?')],
  update: [],
};

// Only these verbs have an arrow in their grammar, so only there is `->`, `>` or ` to ` an arrow.
const ARROW_VERBS: Verb[] = ['mock', 'redirect', 'expose'];

const PORT_PROBLEM = 'A port is a number from 1 to 65535';
const FLOW_PROBLEM = 'A flow is a positive number, like 238 or #238';

function isVerb(word: string): word is Verb {
  return VERBS.some((v) => v.verb === word);
}

/** The verb a typed word names, or null. */
function verbOf(word: string): Verb | null {
  return isVerb(word) ? word : null;
}

function asPort(text: string): number | null {
  if (!/^\d{1,6}$/.test(text)) return null;
  const n = Number(text);
  return n >= 1 && n <= 65535 ? n : null;
}

function asFlow(text: string): number | null {
  const m = /^#?(\d+)$/.exec(text);
  if (!m) return null;
  const n = Number(m[1]);
  return Number.isSafeInteger(n) && n > 0 ? n : null;
}

function choiceProblem(verb: Verb, choices: string[]): string {
  const list = choices.length > 1 ? `${choices.slice(0, -1).join(', ')} or ${choices[choices.length - 1]}` : choices[0];
  return `${verb} takes ${list}`;
}

// The first arrow typed in a verb's rest, as the field should show it: one space on each side,
// and a trailing space kept so that typing can go on. Input that already has `→` is left alone.
function normalizeArrow(rest: string): string {
  if (rest.includes('→')) return rest;
  const m = /\s*(?:->|>)\s*|\s+to\s+/.exec(rest);
  if (!m) return rest;
  const before = rest.slice(0, m.index).trimEnd();
  const after = rest.slice(m.index + m[0].length);
  return `${before ? `${before} ` : ''}→ ${after}`;
}

interface Meaning {
  command: Command | null;
  problem: string | null;
}

const whole = (command: Command): Meaning => ({ command, problem: null });
const notYet: Meaning = { command: null, problem: null };
const wrong = (problem: string): Meaning => ({ command: null, problem });

function interpret(verb: Verb, values: string[], hasArrow: boolean, extra: boolean): Meaning {
  const v0 = values[0] ?? '';
  const v1 = values[1] ?? '';
  switch (verb) {
    case 'capture': {
      if (!v0) return whole({ kind: 'capture', action: 'show' });
      const action = CAPTURE_ACTIONS.find((a) => a === v0.toLowerCase());
      return action ? whole({ kind: 'capture', action: action as 'pause' | 'resume' | 'clear' }) : wrong(choiceProblem(verb, CAPTURE_ACTIONS));
    }
    case 'find':
      return whole({ kind: 'find', text: v0 });
    case 'mock': {
      if (!hasArrow) return whole({ kind: 'mock', url: v0 || null, path: null });
      return v0 && v1 ? whole({ kind: 'mock', url: v0, path: v1 }) : notYet;
    }
    case 'redirect': {
      if (!hasArrow) return v0 ? notYet : whole({ kind: 'redirect', url: null, to: null });
      return v0 && v1 ? whole({ kind: 'redirect', url: v0, to: v1 }) : notYet;
    }
    case 'script':
      return whole({ kind: 'script', url: v0 || null });
    case 'expose': {
      if (!v0 && !hasArrow && !v1) return whole({ kind: 'expose', port: null, host: null, hostPort: null });
      const port = v0 ? asPort(v0) : null;
      if (v0 && port === null) return wrong(PORT_PROBLEM);
      if (!hasArrow || !v1 || port === null) return notYet;
      if (v1.toLowerCase() === 'any') return whole({ kind: 'expose', port, host: null, hostPort: null });
      if (/\s/.test(v1)) return wrong('A host has no spaces');
      const colon = v1.lastIndexOf(':');
      if (colon > 0 && /^\d+$/.test(v1.slice(colon + 1))) {
        const hostPort = asPort(v1.slice(colon + 1));
        if (hostPort === null) return wrong(PORT_PROBLEM);
        return whole({ kind: 'expose', port, host: v1.slice(0, colon), hostPort });
      }
      return whole({ kind: 'expose', port, host: v1, hostPort: null });
    }
    case 'pair': {
      if (!v0) return whole({ kind: 'pair', port: null });
      const port = asPort(v0);
      return port === null ? wrong(PORT_PROBLEM) : whole({ kind: 'pair', port });
    }
    case 'diff': {
      const a = v0 ? asFlow(v0) : null;
      const b = v1 ? asFlow(v1) : null;
      if ((v0 && a === null) || (v1 && b === null)) return wrong(FLOW_PROBLEM);
      if (extra) return wrong('diff compares two flows');
      if (!v0) return whole({ kind: 'diff', a: null, b: null });
      return v1 ? whole({ kind: 'diff', a, b }) : notYet;
    }
    case 'trace':
      return whole({ kind: 'trace', text: v0 });
    case 'connect': {
      if (!v0) return whole({ kind: 'connect', card: null });
      // The first card is this machine: "mac" on a Mac, and "pc" is taken as the same card.
      const word = v0.toLowerCase() === 'pc' ? 'mac' : v0.toLowerCase();
      const card = CARDS.find((c) => c === word);
      return card ? whole({ kind: 'connect', card: card as 'mac' | 'android' | 'ios' | 'agents' }) : wrong(choiceProblem(verb, CARDS));
    }
    case 'skip':
      if (/\s/.test(v0)) return wrong('A host has no spaces');
      return whole({ kind: 'skip', host: v0 || null });
    case 'delegate':
    case 'follow': {
      if (!v0) return notYet;
      const w = v0.toLowerCase();
      return w === 'on' || w === 'off' ? whole({ kind: verb, on: w === 'on' }) : wrong(choiceProblem(verb, ON_OFF));
    }
    case 'theme': {
      if (!v0) return notYet;
      const theme = THEMES.find((t) => t === v0.toLowerCase());
      return theme ? whole({ kind: 'theme', theme }) : wrong(choiceProblem(verb, THEMES));
    }
    case 'layout': {
      if (!v0) return notYet;
      const layout = LAYOUTS.find((l) => l === v0.toLowerCase());
      return layout ? whole({ kind: 'layout', layout: layout as 'right' | 'bottom' | 'hidden' }) : wrong(choiceProblem(verb, LAYOUTS));
    }
    case 'settings':
    case 'sources':
    case 'update':
      return extra ? wrong(`${verb} takes nothing more`) : whole({ kind: verb });
  }
}

/** Reads a line of input. Never throws. */
export function parseCommand(input: string): Parsed {
  const s = (input ?? '').trimStart();
  const word = /^\S*/.exec(s)![0];
  const verb = verbOf(word.toLowerCase());

  if (!verb) {
    // Not a verb (or not typed in full yet): whatever it is, it searches, unless it is a number.
    const trimmed = s.trim();
    let command: Command | null = null;
    if (trimmed) {
      const id = asFlow(trimmed);
      command = id !== null ? { kind: 'jump', id } : { kind: 'find', text: trimmed };
    }
    return { text: s, verb: null, rest: s, slots: [], current: -1, command, problem: null };
  }

  const afterVerb = s.slice(word.length);
  let rest = afterVerb.trimStart();
  const arrows = ARROW_VERBS.includes(verb);
  if (arrows) rest = normalizeArrow(rest);
  // Keep the whitespace typed after a bare verb, so that `mock ` stays `mock `.
  const text = rest ? `${word} ${rest}` : s;

  const specs = GRAMMAR[verb];
  let values: string[] = [];
  let hasArrow = false;
  let extra = false;
  let current = specs.length ? 0 : -1;

  if (arrows) {
    const at = rest.indexOf('→');
    hasArrow = at >= 0;
    values = hasArrow ? [rest.slice(0, at).trim(), rest.slice(at + 1).trim()] : [rest.trim(), ''];
    if (hasArrow) current = 1;
  } else if (verb === 'diff') {
    const tokens = rest.trim().split(/\s+/).filter(Boolean);
    values = [tokens[0] ?? '', tokens[1] ?? ''];
    extra = tokens.length > 2;
    if (/^\S+\s/.test(rest)) current = 1;
  } else if (specs.length) {
    values = [rest.trim()];
  } else {
    extra = rest.trim() !== '';
  }

  const slots: Slot[] = specs.map((spec, i) => ({
    label: spec.label,
    kind: spec.kind,
    value: values[i] ?? '',
    choices: spec.choices ?? [],
    optional: spec.optional ?? false,
    arrow: spec.arrow ?? false,
    question: spec.question,
  }));

  const { command, problem } = interpret(verb, values, hasArrow, extra);
  return { text, verb, rest, slots, current, command, problem };
}

/**
 * The verbs to list while no verb is complete: all of them for empty input, otherwise
 * those whose name starts with what has been typed (case-insensitive). Empty once a verb
 * is complete or when nothing starts that way.
 */
export function matchingVerbs(input: string): VerbInfo[] {
  const s = (input ?? '').trimStart();
  if (!s.trim()) return VERBS;
  if (/\s/.test(s)) return [];
  const lower = s.toLowerCase();
  if (verbOf(lower)) return [];
  return VERBS.filter((v) => v.verb.startsWith(lower));
}

/**
 * Tab: the input with the word being typed completed, followed by a space: the verb
 * (`mo` → `mock `; with several candidates, the first in `VERBS` order) or the word of a
 * `choice` slot (`theme d` → `theme dark`). Null when there is nothing to complete.
 */
export function completeWord(input: string): string | null {
  const s = (input ?? '').trimStart();
  if (!s) return null;
  if (!/\s/.test(s)) {
    const lower = s.toLowerCase();
    const hit = VERBS.find((v) => v.verb.startsWith(lower) && v.verb.length > lower.length);
    return hit ? `${hit.verb} ` : null;
  }
  // A choice word ends the input, so it takes no trailing space.
  const p = parseCommand(s);
  if (!p.verb || p.current < 0 || /\s$/.test(p.text)) return null;
  const slot = p.slots[p.current];
  if (!slot || slot.choices.length === 0 || !slot.value) return null;
  if (slot.kind !== 'choice' && p.verb !== 'expose') return null;
  const typed = slot.value.toLowerCase();
  const hits = slot.choices.filter((c) => c.startsWith(typed) && c.length > typed.length);
  if (hits.length !== 1) return null;
  return p.text.slice(0, p.text.length - slot.value.length) + hits[0];
}

/**
 * Enter on input that is not yet a whole command: the input moved on to the next slot
 * (`redirect api.test/v1/*` → `redirect api.test/v1/* → `). Null when the current slot is
 * still empty or there is no next slot.
 */
export function nextStep(input: string): string | null {
  const p = parseCommand(input);
  if (!p.verb || p.problem || p.current < 0) return null;
  const next = p.slots[p.current + 1];
  if (!next || !p.slots[p.current].value) return null;
  const base = p.text.trimEnd();
  return next.arrow ? `${base} → ` : `${base} `;
}

/** The input with the value of one slot replaced, as when a suggestion is accepted. Later slots are kept. */
export function withSlotValue(input: string, slot: number, value: string): string {
  const p = parseCommand(input);
  if (!p.verb || slot < 0 || slot >= p.slots.length) return input;
  const values = p.slots.map((s) => s.value);
  values[slot] = value.trim();
  const head = p.rest ? p.text.slice(0, p.text.length - p.rest.length) : `${p.text.trimEnd()} `;
  if (ARROW_VERBS.includes(p.verb)) {
    const [left, right] = values;
    if (!right) return `${head}${left}`;
    return `${head}${left ? `${left} ` : ''}→ ${right}`;
  }
  return head + values.filter(Boolean).join(' ');
}

/**
 * A URL pattern as a rule stores it: one typed without a scheme gets a leading `*://`, so
 * that in wildcard mode it matches http and https alike; one with a scheme is kept.
 */
export function storedPattern(url: string): string {
  const t = (url ?? '').trim();
  return /^(?:https?|wss?|\*):\/\//i.test(t) ? t : `*://${t}`;
}
