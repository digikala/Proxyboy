import { describe, expect, it } from 'vitest';
import { isWindowsAgent, keysFor } from './platform';

describe('isWindowsAgent', () => {
  it('tells WebView2 on Windows from WebKit on a Mac', () => {
    expect(isWindowsAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0')).toBe(true);
    expect(isWindowsAgent('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)')).toBe(false);
    expect(isWindowsAgent('')).toBe(false);
  });
});

describe('keysFor', () => {
  it('leaves the keys as written on a Mac', () => {
    expect(keysFor('⌥⌘S', false)).toBe('⌥⌘S');
  });

  it('spells the keys out on Windows', () => {
    expect(keysFor('⌘K', true)).toBe('Ctrl+K');
    expect(keysFor('⌘,', true)).toBe('Ctrl+,');
    expect(keysFor('⌥S', true)).toBe('Alt+S');
    expect(keysFor('⌥⌘S', true)).toBe('Ctrl+Alt+S');
    expect(keysFor('⌘⌫', true)).toBe('Ctrl+Backspace');
    expect(keysFor('⌫', true)).toBe('Backspace');
  });

  it('keeps the words around the keys', () => {
    expect(keysFor('⌘S save · ⌘F find', true)).toBe('Ctrl+S save · Ctrl+F find');
    expect(keysFor('Hide the sources column (⌥⌘S)', true)).toBe('Hide the sources column (Ctrl+Alt+S)');
    expect(keysFor('Space', true)).toBe('Space');
  });
});
