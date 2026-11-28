import { HighlightStyle, StreamLanguage, syntaxHighlighting, type StreamParser } from '@codemirror/language';
import type { Extension } from '@codemirror/state';
import { Tag } from '@lezer/highlight';
import { bracketFolding, httpCompletions } from './httpMessageAssist';

// Syntax colouring for a raw HTTP message, as edited on the Mock screen and shown in the Raw tabs:
//
//   HTTP/1.1 200 OK                 status line (or "GET /path HTTP/1.1" for a request)
//   Content-Type: application/json  headers
//                                   blank line
//   { "ok": true }                  body, coloured as JSON when it looks like JSON
//
// A document that does not start with a start line is treated as body only.

const version = Tag.define();
const method = Tag.define();
const headerName = Tag.define();
const headerValue = Tag.define();
/** What is left of a start line: the path of a request. */
const startText = Tag.define();
const statusInfo = Tag.define();
const statusOk = Tag.define();
const statusRedirect = Tag.define();
const statusClientError = Tag.define();
const statusServerError = Tag.define();
// The body gets its own tags rather than the standard JSON ones: the editor theme also
// styles the standard tags, and two highlighters colouring one token is order-dependent.
const bodyKey = Tag.define();
const bodyString = Tag.define();
const bodyNumber = Tag.define();
const bodyKeyword = Tag.define();
const bodyPunctuation = Tag.define();

const STATUS_TOKENS: Record<string, string> = {
  '1': 'statusInfo',
  '2': 'statusOk',
  '3': 'statusRedirect',
  '4': 'statusClientError',
  '5': 'statusServerError',
};

interface State {
  phase: 'start' | 'headers' | 'body';
}

const START_LINE = /^(HTTP\/\d|[A-Z]+ \S+ HTTP\/\d)/;

const parser: StreamParser<State> = {
  name: 'http-message',
  startState: () => ({ phase: 'start' }),

  // The blank line is what separates the head from the body.
  blankLine(state) {
    state.phase = 'body';
  },

  token(stream, state) {
    if (state.phase === 'start') {
      if (stream.sol() && !stream.match(START_LINE, false)) {
        state.phase = 'body';
        return bodyToken(stream);
      }
      const token = startLineToken(stream);
      if (stream.eol()) state.phase = 'headers';
      return token;
    }
    if (state.phase === 'headers') {
      // The whole head reads as one block, apart from the body. Lines without a colon stay plain.
      if (stream.sol()) {
        if (stream.match(/^[^:\s]+:/)) return 'headerName';
        stream.skipToEnd();
        return null;
      }
      stream.skipToEnd();
      return 'headerValue';
    }
    return bodyToken(stream);
  },

  tokenTable: {
    version,
    method,
    headerName,
    headerValue,
    startText,
    statusInfo,
    statusOk,
    statusRedirect,
    statusClientError,
    statusServerError,
    bodyKey,
    bodyString,
    bodyNumber,
    bodyKeyword,
    bodyPunctuation,
  },
};

function startLineToken(stream: Parameters<StreamParser<State>['token']>[0]): string | null {
  if (stream.eatSpace()) return null;
  if (stream.match(/^HTTP\/\d(\.\d)?/)) return 'version';
  // Status code and reason phrase are coloured together by the class of the code.
  const status = stream.match(/^[1-5]\d\d\b.*/) as RegExpMatchArray | null;
  if (status) return STATUS_TOKENS[status[0][0]];
  if (stream.sol() && stream.match(/^[A-Z]+\b/)) return 'method';
  stream.match(/^\S+/) || stream.next();
  return 'startText';
}

/** JSON-shaped tokens. Anything else (HTML, plain text) simply stays uncoloured. */
function bodyToken(stream: Parameters<StreamParser<State>['token']>[0]): string | null {
  if (stream.eatSpace()) return null;
  if (stream.match(/^"(?:[^"\\]|\\.)*"/)) {
    // A string followed by a colon is an object key.
    return stream.match(/^\s*:/, false) ? 'bodyKey' : 'bodyString';
  }
  if (stream.match(/^-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b/)) return 'bodyNumber';
  if (stream.match(/^(?:true|false|null)\b/)) return 'bodyKeyword';
  if (stream.match(/^[{}[\],:]/)) return 'bodyPunctuation';
  stream.next();
  return null;
}

// Colours come from the app's theme tokens, so they follow the theme.
const style = HighlightStyle.define([
  // The status line and the header lines are wire; only a failing status stands out.
  { tag: [version, method, startText, headerName, headerValue, statusInfo, statusOk, statusRedirect], color: 'var(--color-wire)' },
  { tag: statusClientError, color: 'var(--color-warn)', fontWeight: '600' },
  { tag: statusServerError, color: 'var(--color-err)', fontWeight: '600' },
  // The body, as in lib/codeTheme.ts.
  { tag: [bodyKey, bodyPunctuation], color: 'var(--color-muted)' },
  { tag: bodyString, color: 'var(--color-fg)' },
  { tag: [bodyNumber, bodyKeyword], color: 'var(--color-wire)' },
]);

const language = StreamLanguage.define(parser);

/**
 * CodeMirror support for HTTP messages: colouring (a JSON-shaped body is coloured like
 * the JSON tree), completion of status codes and headers, and collapsible body blocks.
 */
export function httpMessage(): Extension {
  return [language, syntaxHighlighting(style), language.data.of({ autocomplete: httpCompletions }), bracketFolding];
}

/** What a mock file's text will be treated as when it is served. */
export type MessageFormat =
  /** Starts with a valid status line: status, headers and body all come from the text. */
  | { kind: 'http'; status: number }
  /** Starts with "HTTP/" but the status line cannot be read; served as a plain body. */
  | { kind: 'invalid' }
  /** Everything is the body. */
  | { kind: 'body' };

/** Mirrors `parse_http_message` in crates/proxy-core/src/rules/mock.rs. */
export function detectFormat(text: string): MessageFormat {
  if (!text.startsWith('HTTP/')) return { kind: 'body' };
  const firstLine = text.split(/\r?\n/, 1)[0];
  const status = Number(firstLine.split(' ')[1]);
  return Number.isInteger(status) && status >= 100 && status <= 999 ? { kind: 'http', status } : { kind: 'invalid' };
}

/**
 * Pretty-prints the JSON body of a message (or the whole text when it is a plain body).
 * Returns null when the body is not valid JSON.
 */
export function formatJsonBody(text: string): string | null {
  let head = '';
  let body = text;
  if (text.startsWith('HTTP/')) {
    const blank = /\r?\n\r?\n/.exec(text);
    if (!blank) return null;
    head = text.slice(0, blank.index + blank[0].length);
    body = text.slice(blank.index + blank[0].length);
  }
  try {
    return `${head}${JSON.stringify(JSON.parse(body), null, 2)}\n`;
  } catch {
    return null;
  }
}
