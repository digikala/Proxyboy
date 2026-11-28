import { extensionFor } from '../drafts';

/** What a new mock's file starts with: a whole message, so the status and headers are in view to change. */
export const NEW_FILE_TEMPLATE = 'HTTP/1.1 200 OK\ncontent-type: application/json\n\n{\n  \n}\n';

/** The blank line that ends the head of an HTTP message. */
const HEAD_END = /\r?\n\r?\n/;

/** The head of a full message, blank line included; empty for a plain body. */
export function headOf(text: string): string {
  if (!text.startsWith('HTTP/')) return '';
  const end = HEAD_END.exec(text);
  // A head with no blank line after it is all head: the engine sends no body.
  return end ? text.slice(0, end.index + end[0].length) : text;
}

/** What the engine sends as the body. */
export function bodyOf(text: string): string {
  return text.slice(headOf(text).length);
}

/** A plain body made a full message: a status line and a content type above it. */
export function withHead(body: string): string {
  const type = extensionFor(body) === 'json' ? 'application/json' : 'text/plain';
  return `HTTP/1.1 200 OK\nContent-Type: ${type}\n\n${body}`;
}

/** A full message cut back to its body. */
export function withoutHead(text: string): string {
  return bodyOf(text);
}

/**
 * Whether the body parses as JSON, when it is meant to be JSON: the head says so, or
 * it looks like it. Null for a body that is something else, or empty.
 */
export function jsonCheck(text: string): { ok: true } | { ok: false; error: string } | null {
  const head = headOf(text);
  const body = bodyOf(text);
  const declared = /^content-type:[^\n]*json/im.test(head);
  if (!body.trim() || (!declared && extensionFor(body) !== 'json')) return null;
  try {
    JSON.parse(body);
    return { ok: true };
  } catch (error) {
    return { ok: false, error: error instanceof Error ? error.message : String(error) };
  }
}

/** The last part of a path. */
export function baseName(path: string): string {
  return path.replace(/\/+$/, '').split('/').pop() ?? '';
}
