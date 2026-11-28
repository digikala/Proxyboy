import { describe, expect, it } from 'vitest';
import { readStored, writeStored } from './storage';

function memory(initial: Record<string, string> = {}): Storage & { data: Map<string, string> } {
  const data = new Map(Object.entries(initial));
  return {
    data,
    get length() { return data.size; },
    clear: () => data.clear(),
    getItem: (k: string) => data.get(k) ?? null,
    key: (i: number) => [...data.keys()][i] ?? null,
    removeItem: (k: string) => void data.delete(k),
    setItem: (k: string, v: string) => void data.set(k, v),
  };
}

const broken = {
  getItem() { throw new Error('denied'); },
  setItem() { throw new Error('denied'); },
} as unknown as Storage;

describe('storage', () => {
  it('reads the value under its key', () => {
    const s = memory({ 'proxyboy.theme': 'dark' });
    expect(readStored('theme', s)).toBe('dark');
  });

  it('gives null when nothing is stored', () => {
    expect(readStored('theme', memory())).toBeNull();
  });

  it('writes under the proxyboy. prefix', () => {
    const s = memory();
    writeStored('theme', 'dark', s);
    expect([...s.data.keys()]).toEqual(['proxyboy.theme']);
  });

  it('survives a storage that throws', () => {
    expect(readStored('theme', broken)).toBeNull();
    expect(() => writeStored('theme', 'dark', broken)).not.toThrow();
  });

  it('survives no storage at all', () => {
    expect(readStored('theme', null)).toBeNull();
    expect(() => writeStored('theme', 'dark', null)).not.toThrow();
  });
});
