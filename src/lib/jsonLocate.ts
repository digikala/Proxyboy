// Where each value of a JSON text sits, by the same paths `diffJson` gives its differences.
// The Diff screen uses it to mark differences inside the text areas, whatever the layout
// of the pasted text (one minified line or pretty-printed).

import { memberPath } from './jsonDiff';

export interface Location {
  /** The value's first character and the one after its last. */
  from: number;
  to: number;
  /** Where the member name starts for an object member; `from` otherwise. */
  keyFrom: number;
}

/**
 * Every value's place in `text`, keyed by path (`$`, `$.items[2].name`, `$["a b"]`). Null when
 * the text is not one JSON value. A name given twice keeps the last one, as JSON.parse does.
 */
export function locateJson(text: string): Map<string, Location> | null {
  const out = new Map<string, Location>();
  let at = 0;

  const space = () => {
    while (at < text.length) {
      const c = text.charCodeAt(at);
      if (c !== 0x20 && c !== 0x09 && c !== 0x0a && c !== 0x0d) break;
      at++;
    }
  };

  /** Skips a string starting at `at` and returns its decoded value. */
  const string = (): string => {
    if (text[at] !== '"') throw new SyntaxError();
    const start = at++;
    while (at < text.length && text[at] !== '"') at += text[at] === '\\' ? 2 : 1;
    if (at >= text.length) throw new SyntaxError();
    at++;
    return JSON.parse(text.slice(start, at)) as string;
  };

  const value = (path: string, keyFrom: number) => {
    space();
    const from = at;
    const c = text[at];
    if (c === '{') {
      at++;
      space();
      if (text[at] === '}') at++;
      else {
        for (;;) {
          space();
          const memberFrom = at;
          const key = string();
          space();
          if (text[at++] !== ':') throw new SyntaxError();
          value(memberPath(path, key), memberFrom);
          space();
          if (text[at] === ',') at++;
          else if (text[at] === '}') {
            at++;
            break;
          } else throw new SyntaxError();
        }
      }
    } else if (c === '[') {
      at++;
      space();
      if (text[at] === ']') at++;
      else {
        for (let index = 0; ; index++) {
          value(`${path}[${index}]`, -1);
          space();
          if (text[at] === ',') at++;
          else if (text[at] === ']') {
            at++;
            break;
          } else throw new SyntaxError();
        }
      }
    } else if (c === '"') {
      string();
    } else {
      // A number, true, false or null: runs until a delimiter.
      while (at < text.length && !/[\s,\]}:]/.test(text[at])) at++;
      if (at === from) throw new SyntaxError();
    }
    out.set(path, { from, to: at, keyFrom: keyFrom < 0 ? from : keyFrom });
  };

  try {
    value('$', -1);
    space();
    return at === text.length ? out : null;
  } catch {
    return null;
  }
}
