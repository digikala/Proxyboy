import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { THEMES, themeBase } from './theme';

const root = new URL('../../', import.meta.url);
const css = readFileSync(new URL('src/index.css', root), 'utf8');
const html = readFileSync(new URL('index.html', root), 'utf8');

/** The token names a block of index.css sets. */
function tokens(block: string): Set<string> {
  return new Set([...block.matchAll(/(--[\w-]+):/g)].map((m) => m[1]));
}

function themeBlock(id: string): string {
  const m = new RegExp(`:root\\[data-theme="${id}"\\] \\{([\\s\\S]*?)\\n\\}`).exec(css);
  if (!m) throw new Error(`no block for ${id}`);
  return m[1];
}

describe('themes', () => {
  it('index.html accepts the same ids before first paint', () => {
    const list = /\[([^\]]*)\]\.indexOf\(theme\)/.exec(html)?.[1];
    expect(list?.split(',').map((s) => s.trim().replace(/'/g, ''))).toEqual(THEMES.map((t) => t.id));
  });

  it('every theme past dark sets every token the base sets, and its color-scheme', () => {
    const base = tokens(/@theme \{([\s\S]*?)\n\}/.exec(css)![1]);
    base.delete('--font-sans');
    base.delete('--font-mono');
    for (const t of THEMES.filter((t) => t.id !== 'dark' && t.id !== 'light')) {
      const block = themeBlock(t.id);
      expect([...base].filter((name) => !tokens(block).has(name)), t.id).toEqual([]);
      expect(block, t.id).toContain(`color-scheme: ${themeBase(t.id)};`);
    }
  });
});
