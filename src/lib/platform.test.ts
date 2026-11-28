import { describe, expect, it } from 'vitest';
import { archLabel, endsLikeFolder, expandHomePath, homeRelative, isWindowsAgent, keysFor } from './platform';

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

describe('expandHomePath', () => {
  it('puts the home folder in place of a leading tilde', () => {
    expect(expandHomePath('~/mocks/a.json', '/Users/me', false)).toBe('/Users/me/mocks/a.json');
    expect(expandHomePath('~/mocks/', '/Users/me/', false)).toBe('/Users/me/mocks/');
    expect(expandHomePath('~', '/Users/me', false)).toBe('/Users/me');
  });

  it('leaves other paths as written', () => {
    for (const path of ['/tmp/a.json', '~other/a.json', 'a/~/b', '']) expect(expandHomePath(path, '/Users/me', false)).toBe(path);
    // A backslash after the tilde is part of a file name on a Mac.
    expect(expandHomePath('~\\a.json', '/Users/me', false)).toBe('~\\a.json');
  });

  it('takes either slash on Windows', () => {
    expect(expandHomePath('~\\mocks\\a.json', 'C:\\Users\\me', true)).toBe('C:\\Users\\me\\mocks\\a.json');
    expect(expandHomePath('~/mocks/a.json', 'C:\\Users\\me\\', true)).toBe('C:\\Users\\me/mocks/a.json');
  });
});

describe('endsLikeFolder', () => {
  it('is a trailing slash, and a trailing backslash on Windows only', () => {
    expect(endsLikeFolder('~/mocks/', false)).toBe(true);
    expect(endsLikeFolder('~/mocks', false)).toBe(false);
    expect(endsLikeFolder('C:\\mocks\\', true)).toBe(true);
    expect(endsLikeFolder('mocks\\', false)).toBe(false);
  });
});

describe('archLabel', () => {
  it('names a download the way its system does', () => {
    expect(archLabel('arm64')).toBe('Apple silicon');
    expect(archLabel('x64')).toBe('Intel');
    expect(archLabel('windows-arm64')).toBe('ARM64');
    expect(archLabel('windows-x64')).toBe('x64');
    expect(archLabel('riscv64')).toBe('riscv64');
  });
});

describe('homeRelative', () => {
  it('shortens a path inside the home folder on either system', () => {
    expect(homeRelative('/Users/me/Downloads/Proxyboy-1.2.0-arm64.zip')).toBe('~/Downloads/Proxyboy-1.2.0-arm64.zip');
    expect(homeRelative('C:\\Users\\me\\Downloads\\Proxyboy-1.2.0-windows-x64.zip')).toBe('~\\Downloads\\Proxyboy-1.2.0-windows-x64.zip');
    expect(homeRelative('/Volumes/Data/x.zip')).toBe('/Volumes/Data/x.zip');
    expect(homeRelative('D:\\Downloads\\x.zip')).toBe('D:\\Downloads\\x.zip');
  });
});
