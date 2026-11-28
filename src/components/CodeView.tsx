import { useEffect, useRef } from 'react';
import { basicSetup, EditorView } from 'codemirror';
import { Compartment, EditorState, Prec, StateEffect, StateField, type Extension, type Text } from '@codemirror/state';
import { Decoration, keymap, type DecorationSet } from '@codemirror/view';
import { json } from '@codemirror/lang-json';
import { xml } from '@codemirror/lang-xml';
import { html } from '@codemirror/lang-html';
import { javascript } from '@codemirror/lang-javascript';
import type { BodyLanguage } from '../lib/format';
import { codeTheme } from '../lib/codeTheme';
import { httpMessage } from '../lib/httpMessageLanguage';
import { useUi } from '../store/ui';

function languageExtension(language: BodyLanguage): Extension {
  switch (language) {
    case 'json':
      return json();
    case 'xml':
      return xml();
    case 'html':
      return html();
    case 'javascript':
      return javascript();
    case 'http':
      return httpMessage();
    default:
      // CSS and plain text render without a grammar.
      return [];
  }
}

// ---------------------------------------------------------------- find
// The pane's own find box drives this, so matches stay highlighted while the user is
// typing outside the editor (CodeMirror's built-in search only highlights with its panel open).

/** Decorating more matches than this would cost more than it tells the reader. */
export const MAX_FIND_MATCHES = 5000;

interface FindValue {
  query: string;
  /** Start offsets of every match, capped at MAX_FIND_MATCHES. */
  matches: number[];
  /** Position in `matches` of the match the user is on. */
  current: number;
  decorations: DecorationSet;
}

const NO_FIND: FindValue = { query: '', matches: [], current: 0, decorations: Decoration.none };
const setFind = StateEffect.define<{ query: string; index: number }>();
const matchMark = Decoration.mark({ class: 'cm-find-match' });
const currentMark = Decoration.mark({ class: 'cm-find-match cm-find-current' });

function computeFind(doc: Text, query: string, index: number): FindValue {
  if (!query) return NO_FIND;
  const text = doc.toString();
  let haystack = text.toLowerCase();
  let needle = query.toLowerCase();
  // A few characters change length when lower-cased, which would shift every offset
  // after them; fall back to an exact-case search for such documents.
  if (haystack.length !== text.length || needle.length !== query.length) {
    haystack = text;
    needle = query;
  }
  const matches: number[] = [];
  for (let at = haystack.indexOf(needle); at !== -1 && matches.length < MAX_FIND_MATCHES; at = haystack.indexOf(needle, at + needle.length)) {
    matches.push(at);
  }
  if (matches.length === 0) return { query, matches, current: 0, decorations: Decoration.none };
  // The caller counts up and down without knowing the total, so wrap here.
  const current = ((index % matches.length) + matches.length) % matches.length;
  const decorations = Decoration.set(matches.map((from, i) => (i === current ? currentMark : matchMark).range(from, from + needle.length)));
  return { query, matches, current, decorations };
}

const findField = StateField.define<FindValue>({
  create: () => NO_FIND,
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setFind)) return computeFind(tr.state.doc, effect.value.query, effect.value.index);
    }
    return tr.docChanged && value.query ? computeFind(tr.state.doc, value.query, value.current) : value;
  },
  provide: (field) => EditorView.decorations.from(field, (value) => value.decorations),
});

// ---------------------------------------------------------------- marks
// Ranges the owner wants coloured, such as the Diff screen's differences. They follow edits
// until the owner sends a new set for the new text.

export interface CodeMark {
  from: number;
  to: number;
  /** A CSS class for the range. */
  className: string;
}

const setMarks = StateEffect.define<DecorationSet>();

const marksField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setMarks)) return effect.value;
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (field) => EditorView.decorations.from(field),
});

function markSet(marks: CodeMark[], length: number): DecorationSet {
  const ranges = marks.filter((m) => m.from < m.to && m.to <= length).map((m) => Decoration.mark({ class: m.className }).range(m.from, m.to));
  return Decoration.set(ranges, true);
}

/**
 * The search panel's next/previous select a match while the editor is unfocused. CodeMirror then
 * takes a click as one inside that selection whenever the page's selection is elsewhere or gone
 * (WebKit drops it when a button is clicked) and leaves the click to the browser, which selects
 * text instead of placing the cursor. Collapsing the selection first lets CodeMirror place it.
 */
const clickAfterFind = EditorView.domEventHandlers({
  mousedown(event, view) {
    const { main } = view.state.selection;
    if (!view.hasFocus && !main.empty && event.button === 0 && !event.shiftKey) {
      view.dispatch({ selection: { anchor: main.head } });
    }
    return false;
  },
});

interface CodeViewProps {
  value: string;
  language?: BodyLanguage;
  /** When provided the view is editable and reports every change. */
  onChange?: (value: string) => void;
  wrap?: boolean;
  /** Text to highlight (case-insensitive) and which match to scroll to; the index may be any integer. */
  find?: { query: string; index: number };
  /** Reports the number of matches whenever the query or the content changes. */
  onFindCount?: (count: number) => void;
  /** Called on Cmd/Ctrl+F so the owner can focus its find box instead of CodeMirror's panel. */
  onFindRequest?: () => void;
  /** Called on Cmd/Ctrl+S. */
  onSaveRequest?: () => void;
  /** Ranges to colour, and the text they were found in: they are applied only while the editor holds that text. */
  marks?: { text: string; ranges: CodeMark[] };
}

/** CodeMirror wrapper: read-only viewer by default, editor when onChange is given. */
export function CodeView({ value, language = 'text', onChange, wrap = true, find, onFindCount, onFindRequest, onSaveRequest, marks }: CodeViewProps) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const languageSlot = useRef(new Compartment());
  const themeSlot = useRef(new Compartment());
  const theme = useUi((s) => s.theme);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const onFindCountRef = useRef(onFindCount);
  onFindCountRef.current = onFindCount;
  const onFindRequestRef = useRef(onFindRequest);
  onFindRequestRef.current = onFindRequest;
  const onSaveRequestRef = useRef(onSaveRequest);
  onSaveRequestRef.current = onSaveRequest;
  const editable = onChange !== undefined;
  const ownsFind = onFindRequest !== undefined;

  useEffect(() => {
    const instance = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: value,
        extensions: [
          // Ahead of basicSetup's own Mod-f binding.
          ownsFind
            ? Prec.highest(
                keymap.of([
                  {
                    key: 'Mod-f',
                    run: () => {
                      onFindRequestRef.current?.();
                      return true;
                    },
                  },
                ]),
              )
            : [],
          // Always bound: without an owner it still stops the webview's "save page" default.
          keymap.of([
            {
              key: 'Mod-s',
              run: () => {
                onSaveRequestRef.current?.();
                return true;
              },
            },
          ]),
          basicSetup,
          clickAfterFind,
          themeSlot.current.of(codeTheme(theme)),
          findField,
          marksField,
          languageSlot.current.of(languageExtension(language)),
          wrap ? EditorView.lineWrapping : [],
          EditorState.readOnly.of(!editable),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) onChangeRef.current?.(update.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = instance;
    return () => {
      instance.destroy();
      view.current = null;
    };
    // The editor is created once per mode; value, language and find are synced below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editable, wrap, ownsFind]);

  useEffect(() => {
    const instance = view.current;
    if (!instance) return;
    // Skip when the change came from typing, otherwise the cursor would jump.
    if (instance.state.doc.toString() !== value) {
      instance.dispatch({ changes: { from: 0, to: instance.state.doc.length, insert: value } });
    }
  }, [value]);

  useEffect(() => {
    view.current?.dispatch({ effects: languageSlot.current.reconfigure(languageExtension(language)) });
  }, [language]);

  useEffect(() => {
    view.current?.dispatch({ effects: themeSlot.current.reconfigure(codeTheme(theme)) });
  }, [theme]);

  // Declared after the value sync so a new document is searched, not the previous one.
  const query = find?.query ?? '';
  const index = find?.index ?? 0;
  useEffect(() => {
    const instance = view.current;
    if (!instance) return;
    instance.dispatch({ effects: setFind.of({ query, index }) });
    const found = instance.state.field(findField);
    if (found.matches.length > 0) {
      instance.dispatch({ effects: EditorView.scrollIntoView(found.matches[found.current], { y: 'center' }) });
    }
    onFindCountRef.current?.(found.matches.length);
  }, [query, index, value, editable, wrap, ownsFind]);

  // After the value sync, so marks found in the new text land on it.
  useEffect(() => {
    const instance = view.current;
    if (!instance) return;
    const doc = instance.state.doc;
    if (!marks) instance.dispatch({ effects: setMarks.of(Decoration.none) });
    // Older marks keep following the edits until marks for the current text arrive.
    else if (doc.toString() === marks.text) instance.dispatch({ effects: setMarks.of(markSet(marks.ranges, doc.length)) });
  }, [marks, value, editable, wrap, ownsFind]);

  return <div ref={host} className="h-full min-h-0 overflow-hidden" />;
}
