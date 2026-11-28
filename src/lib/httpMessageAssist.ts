import { insertCompletionText, pickedCompletion, startCompletion, type Completion, type CompletionContext, type CompletionResult } from '@codemirror/autocomplete';
import { foldService } from '@codemirror/language';
import type { EditorState, Text } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';

// Editing help for HTTP messages (see httpMessageLanguage.ts):
// - completions for the status line, header names and common header values
// - folding of { } and [ ] blocks in the body

// ---------------------------------------------------------------- completion data

const STATUSES: [number, string][] = [
  [100, 'Continue'],
  [101, 'Switching Protocols'],
  [102, 'Processing'],
  [103, 'Early Hints'],
  [200, 'OK'],
  [201, 'Created'],
  [202, 'Accepted'],
  [203, 'Non-Authoritative Information'],
  [204, 'No Content'],
  [205, 'Reset Content'],
  [206, 'Partial Content'],
  [207, 'Multi-Status'],
  [300, 'Multiple Choices'],
  [301, 'Moved Permanently'],
  [302, 'Found'],
  [303, 'See Other'],
  [304, 'Not Modified'],
  [305, 'Use Proxy'],
  [307, 'Temporary Redirect'],
  [308, 'Permanent Redirect'],
  [400, 'Bad Request'],
  [401, 'Unauthorized'],
  [402, 'Payment Required'],
  [403, 'Forbidden'],
  [404, 'Not Found'],
  [405, 'Method Not Allowed'],
  [406, 'Not Acceptable'],
  [408, 'Request Timeout'],
  [409, 'Conflict'],
  [410, 'Gone'],
  [411, 'Length Required'],
  [412, 'Precondition Failed'],
  [413, 'Content Too Large'],
  [414, 'URI Too Long'],
  [415, 'Unsupported Media Type'],
  [416, 'Range Not Satisfiable'],
  [417, 'Expectation Failed'],
  [418, "I'm a teapot"],
  [421, 'Misdirected Request'],
  [422, 'Unprocessable Content'],
  [423, 'Locked'],
  [425, 'Too Early'],
  [426, 'Upgrade Required'],
  [428, 'Precondition Required'],
  [429, 'Too Many Requests'],
  [431, 'Request Header Fields Too Large'],
  [451, 'Unavailable For Legal Reasons'],
  [500, 'Internal Server Error'],
  [501, 'Not Implemented'],
  [502, 'Bad Gateway'],
  [503, 'Service Unavailable'],
  [504, 'Gateway Timeout'],
  [505, 'HTTP Version Not Supported'],
  [507, 'Insufficient Storage'],
  [511, 'Network Authentication Required'],
];

/**
 * Response headers worth offering, each with values that are common enough to complete.
 * Content-Length, Content-Encoding, Transfer-Encoding and Connection are left out on
 * purpose: the proxy sets those itself when it serves a mocked response.
 */
const HEADERS: Record<string, string[]> = {
  'Accept-Ranges': ['bytes', 'none'],
  'Access-Control-Allow-Credentials': ['true'],
  'Access-Control-Allow-Headers': ['*', 'Content-Type, Authorization'],
  'Access-Control-Allow-Methods': ['GET, POST, PUT, PATCH, DELETE, OPTIONS', '*'],
  'Access-Control-Allow-Origin': ['*'],
  'Access-Control-Expose-Headers': ['*'],
  'Access-Control-Max-Age': ['600', '86400'],
  Age: ['0'],
  Allow: ['GET, HEAD', 'GET, POST, PUT, PATCH, DELETE, OPTIONS'],
  'Cache-Control': ['no-cache', 'no-store', 'max-age=0', 'max-age=3600', 'public, max-age=31536000, immutable', 'private', 'must-revalidate'],
  'Content-Disposition': ['inline', 'attachment', 'attachment; filename="file.json"'],
  'Content-Language': ['en', 'fa'],
  'Content-Security-Policy': ["default-src 'self'"],
  'Content-Type': [
    'application/json',
    'application/json; charset=utf-8',
    'text/plain; charset=utf-8',
    'text/html; charset=utf-8',
    'application/xml',
    'application/x-www-form-urlencoded',
    'application/octet-stream',
    'application/javascript',
    'application/pdf',
    'text/css',
    'text/csv',
    'text/event-stream',
    'image/png',
    'image/jpeg',
    'image/webp',
    'image/svg+xml',
    'multipart/form-data',
  ],
  Date: [],
  ETag: ['"abc123"', 'W/"abc123"'],
  Expires: ['0'],
  'Last-Modified': [],
  Link: [],
  Location: ['/', 'https://'],
  Pragma: ['no-cache'],
  'Referrer-Policy': ['no-referrer', 'same-origin', 'strict-origin-when-cross-origin'],
  'Retry-After': ['1', '30', '120'],
  Server: [],
  'Set-Cookie': ['name=value; Path=/; HttpOnly', 'name=value; Path=/; Secure; HttpOnly; SameSite=Lax', 'name=; Max-Age=0; Path=/'],
  'Strict-Transport-Security': ['max-age=31536000; includeSubDomains'],
  Vary: ['Accept-Encoding', 'Origin', 'Accept-Encoding, Origin'],
  'WWW-Authenticate': ['Bearer', 'Basic realm="Restricted"'],
  'X-Content-Type-Options': ['nosniff'],
  'X-Frame-Options': ['DENY', 'SAMEORIGIN'],
  'X-Request-ID': [],
  'X-XSS-Protection': ['0', '1; mode=block'],
};

const HEADER_VALUES = new Map(Object.entries(HEADERS).map(([name, values]) => [name.toLowerCase(), values]));

/** Replaces from `from` to the end of the line, so picking "404 Not Found" over "200 OK" leaves no remainder. */
function replaceRestOfLine(text: string): Completion['apply'] {
  return (view: EditorView, completion: Completion, from: number) => {
    const lineEnd = view.state.doc.lineAt(from).to;
    view.dispatch({ ...insertCompletionText(view.state, text, from, lineEnd), annotations: pickedCompletion.of(completion) });
  };
}

const STATUS_OPTIONS: Completion[] = STATUSES.map(([code, reason]) => ({
  label: `${code} ${reason}`,
  type: 'constant',
  apply: replaceRestOfLine(`${code} ${reason}`),
}));

const HEADER_OPTIONS: Completion[] = Object.entries(HEADERS).map(([name, values]) => ({
  label: name,
  type: 'property',
  apply(view: EditorView, completion: Completion, from: number, to: number) {
    view.dispatch({ ...insertCompletionText(view.state, `${name}: `, from, to), annotations: pickedCompletion.of(completion) });
    // Go straight on to the header's known values, if it has any.
    if (values.length) startCompletion(view);
  },
}));

// ---------------------------------------------------------------- completion source

/** How many lines are looked at to find where the head ends. Real heads are far shorter. */
const MAX_HEAD_LINES = 300;

/** True when `lineNumber` belongs to the status line / headers of a message that has a head at all. */
function inHead(state: EditorState, lineNumber: number): boolean {
  const first = state.doc.line(1).text;
  // While the first line is still being typed it is a prefix of "HTTP/"; a file that
  // starts with anything else is a plain body with no head.
  if (!first.startsWith('HTTP/') && !'HTTP/'.startsWith(first)) return false;
  if (lineNumber > MAX_HEAD_LINES) return false;
  for (let n = 2; n < lineNumber; n++) {
    if (state.doc.line(n).text.trim() === '') return false;
  }
  return true;
}

export function httpCompletions(context: CompletionContext): CompletionResult | null {
  const { state, pos } = context;
  const line = state.doc.lineAt(pos);
  if (!inHead(state, line.number)) return null;
  const before = line.text.slice(0, pos - line.from);

  if (line.number === 1) {
    // "HTTP/1.1 4|" → status codes; the typed digits narrow the list.
    const status = /^HTTP\/\d(?:\.\d)?\s+(\d{0,3})$/.exec(before);
    if (status) {
      if (!status[1] && !context.explicit && !/\s$/.test(before)) return null;
      return { from: pos - status[1].length, options: STATUS_OPTIONS, validFor: /^\d{0,3}$/ };
    }
    // An empty or half-typed first line → a whole status line.
    if (before.length < 'HTTP/1.1'.length && 'HTTP/1.1'.startsWith(before) && (before || context.explicit)) {
      return { from: line.from, options: [{ label: 'HTTP/1.1 200 OK', type: 'keyword', apply: replaceRestOfLine('HTTP/1.1 200 OK') }] };
    }
    return null;
  }

  // "Cont|" at the start of a line → header names.
  if (/^[A-Za-z][A-Za-z0-9-]*$/.test(before) || (before === '' && context.explicit)) {
    return { from: line.from, options: HEADER_OPTIONS, validFor: /^[A-Za-z0-9-]*$/ };
  }

  // "Content-Type: app|" → values known for that header.
  const header = /^([A-Za-z0-9-]+):[ \t]*(.*)$/.exec(before);
  if (header) {
    const values = HEADER_VALUES.get(header[1].toLowerCase());
    if (!values?.length) return null;
    return { from: pos - header[2].length, options: values.map((value) => ({ label: value, type: 'text' })), validFor: /^[^\n]*$/ };
  }
  return null;
}

// ---------------------------------------------------------------- folding

/** Scanning further than this for a closing bracket is not worth blocking the editor for. */
const MAX_FOLD_SCAN = 2_000_000;

/**
 * Position of the last `{` or `[` on a line that is not closed on that same line, or -1.
 * Brackets inside double-quoted strings do not count.
 */
export function lastUnclosedOpener(line: string): number {
  const open: number[] = [];
  let inString = false;
  for (let i = 0; i < line.length; i++) {
    const ch = line[i];
    if (inString) {
      if (ch === '\\') i++;
      else if (ch === '"') inString = false;
    } else if (ch === '"') inString = true;
    else if (ch === '{' || ch === '[') open.push(i);
    else if (ch === '}' || ch === ']') open.pop();
  }
  return open.length ? open[open.length - 1] : -1;
}

/** Offset of the bracket that closes the one just before `from`, or -1 if it is never closed. */
export function findClosingBracket(doc: Text, from: number): number {
  let depth = 1;
  let inString = false;
  let escaped = false;
  let offset = from;
  const limit = Math.min(doc.length, from + MAX_FOLD_SCAN);
  // Walk the document chunk by chunk instead of copying megabytes into one string.
  for (const cursor = doc.iterRange(from, limit); !cursor.next().done; ) {
    const chunk = cursor.value;
    for (let i = 0; i < chunk.length; i++) {
      const ch = chunk[i];
      if (inString) {
        if (escaped) escaped = false;
        else if (ch === '\\') escaped = true;
        // JSON strings cannot span lines; a stray quote must not swallow the rest of the file.
        else if (ch === '"' || ch === '\n') inString = false;
      } else if (ch === '"') inString = true;
      else if (ch === '{' || ch === '[') depth++;
      else if ((ch === '}' || ch === ']') && --depth === 0) return offset + i;
    }
    offset += chunk.length;
  }
  return -1;
}

/**
 * Makes every multi-line { } and [ ] block collapsible, like in an IDE. The stream
 * parser used for HTTP messages has no syntax tree to fold by, so this matches brackets.
 */
export const bracketFolding = foldService.of((state, lineStart, lineEnd) => {
  const opener = lastUnclosedOpener(state.doc.sliceString(lineStart, lineEnd));
  if (opener < 0) return null;
  const from = lineStart + opener + 1;
  const to = findClosingBracket(state.doc, from);
  // Nothing to hide when the block is unclosed or ends on the same line.
  if (to < 0 || to <= lineEnd) return null;
  return { from, to };
});
