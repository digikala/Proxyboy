import { jsonLanguage } from '@codemirror/lang-json';
import { HighlightStyle, syntaxHighlighting } from '@codemirror/language';
import type { Extension } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { tags as t } from '@lezer/highlight';
import { themeBase, type Theme } from './theme';

// The editor's colours, built from the app's tokens so one description serves every
// theme. Syntax follows the same few rules as the JSON tree: keys muted, strings in the
// text colour, numbers, booleans, null and keywords in wire, comments faint.

const chrome = {
  '&': { color: 'var(--color-fg)', backgroundColor: 'transparent' },
  '.cm-content': { caretColor: 'var(--color-fg)', padding: '10px 0' },
  '.cm-cursor, .cm-dropCursor': { borderLeftColor: 'var(--color-fg)' },
  '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': {
    backgroundColor: 'var(--color-wire-bg)',
  },
  // The line the cursor is on, once the editor has the cursor: a viewer has no line to point at.
  '.cm-activeLine': { backgroundColor: 'transparent' },
  '&.cm-focused .cm-activeLine': { backgroundColor: 'var(--color-hover)' },
  '.cm-gutters': { backgroundColor: 'transparent', color: 'var(--color-faint)', border: 'none' },
  '.cm-activeLineGutter': { backgroundColor: 'transparent' },
  '&.cm-focused .cm-activeLineGutter': { color: 'var(--color-muted)' },
  '.cm-lineNumbers .cm-gutterElement': { minWidth: '36px', padding: '0 0 0 14px' },
  '.cm-foldGutter .cm-gutterElement': { padding: '0 4px' },
  '.cm-foldPlaceholder': { backgroundColor: 'var(--color-raised)', border: '1px solid var(--color-strong)', color: 'var(--color-muted)' },
  '&.cm-focused .cm-matchingBracket, &.cm-focused .cm-nonmatchingBracket': { backgroundColor: 'var(--color-tint)', outline: '1px solid var(--color-strong)' },
  '.cm-selectionMatch': { backgroundColor: 'var(--color-tint)' },
  '.cm-searchMatch': { backgroundColor: 'var(--color-mark-dim)' },
  '.cm-searchMatch.cm-searchMatch-selected': { backgroundColor: 'var(--color-mark)', color: 'var(--color-on-mark)' },
  '.cm-panels': { backgroundColor: 'var(--color-panel)', color: 'var(--color-fg)' },
  '.cm-panels.cm-panels-top': { borderBottom: '1px solid var(--color-line)' },
  '.cm-panels.cm-panels-bottom': { borderTop: '1px solid var(--color-line)' },
  '.cm-textfield': { backgroundColor: 'var(--color-field)', border: '1px solid var(--color-strong)', borderRadius: '5px', color: 'var(--color-fg)' },
  '.cm-button': { backgroundImage: 'none', backgroundColor: 'var(--color-raised)', border: '1px solid var(--color-strong)', borderRadius: '5px', color: 'var(--color-fg)' },
  '.cm-tooltip': { backgroundColor: 'var(--color-menu)', border: '1px solid var(--color-strong)', borderRadius: '8px', color: 'var(--color-fg)', overflow: 'hidden' },
  '.cm-tooltip-autocomplete > ul': { fontFamily: 'var(--font-mono)' },
  '.cm-tooltip-autocomplete > ul > li[aria-selected]': { backgroundColor: 'var(--color-select)', color: 'var(--color-fg)' },
  '.cm-completionDetail': { color: 'var(--color-faint)' },
  '.cm-completionMatchedText': { textDecoration: 'none', fontWeight: '600' },
};

const wire = { color: 'var(--color-wire)' };
const muted = { color: 'var(--color-muted)' };

const syntax = HighlightStyle.define([
  { tag: t.comment, color: 'var(--color-faint)' },
  { tag: [t.string, t.special(t.string), t.attributeValue], color: 'var(--color-fg)' },
  { tag: [t.number, t.bool, t.null, t.atom, t.keyword, t.self, t.tagName, t.regexp, t.escape], ...wire },
  // The key of an object literal, and of a tag: its attributes.
  { tag: [t.definition(t.propertyName), t.attributeName], ...muted },
  { tag: [t.angleBracket, t.processingInstruction, t.documentMeta], color: 'var(--color-faint)' },
  { tag: t.invalid, color: 'var(--color-err)' },
]);

/** In JSON every property name is a key, and the brackets and commas step back. */
const jsonSyntax = HighlightStyle.define(
  [
    { tag: t.propertyName, ...muted },
    { tag: [t.squareBracket, t.brace, t.separator], ...muted },
  ],
  { scope: jsonLanguage },
);

const dark = EditorView.theme(chrome, { dark: true });
const light = EditorView.theme(chrome, { dark: false });
const highlighting = [syntaxHighlighting(syntax), syntaxHighlighting(jsonSyntax)];

/** The theme's base, dark or light, only decides what CodeMirror falls back to where `chrome` is silent. */
export function codeTheme(theme: Theme): Extension {
  return [themeBase(theme) === 'dark' ? dark : light, highlighting];
}
