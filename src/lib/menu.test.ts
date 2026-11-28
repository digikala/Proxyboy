import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { parseCommand } from './command';
import { MENU_IDS, THEME_ITEM_PREFIX, menuAction, menuThemes, type MenuContext } from './menu';
import { THEMES } from './theme';

const rust = readFileSync(new URL('../../src-tauri/src/menu.rs', import.meta.url), 'utf8');

/** The `id` module of menu.rs, as const name → id. */
function rustIds(): Map<string, string> {
  const block = /pub mod id \{([\s\S]*?)\n\}/.exec(rust)![1];
  return new Map([...block.matchAll(/pub const ([A-Z_]+): &str = "([^"]+)";/g)].map((m) => [m[1], m[2]]));
}

/** Item id → the accelerator menu.rs gives it. */
function rustAccelerators(): Map<string, string> {
  const ids = rustIds();
  const found = new Map<string, string>();
  for (const m of rust.matchAll(/id::([A-Z_]+), "[^"]*", Some\("([^"]+)"\)/g)) found.set(ids.get(m[1])!, m[2]);
  for (const m of rust.matchAll(/with_id\(id::([A-Z_]+), "[^"]*"\)\.accelerator\("([^"]+)"\)/g)) found.set(ids.get(m[1])!, m[2]);
  return found;
}

const now: MenuContext = { capturing: true, follow: false, agents: false };

describe('menu ids', () => {
  it('match the ids menu.rs builds the menu with', () => {
    expect([...rustIds().values()].sort()).toEqual([...MENU_IDS].sort());
  });

  it('name theme items the way menu.rs reads them', () => {
    expect(rust).toContain(`const THEME_PREFIX: &str = "${THEME_ITEM_PREFIX}";`);
  });

  it('each do something', () => {
    for (const id of MENU_IDS) expect(menuAction(id, now), id).not.toBeNull();
  });

  it('leave unknown ids alone', () => {
    expect(menuAction('nonsense', now)).toBeNull();
    expect(menuAction(`${THEME_ITEM_PREFIX}nonsense`, now)).toBeNull();
  });
});

describe('menu commands', () => {
  // What an item does is what typing this does.
  const typed: Record<string, string> = {
    update: 'update',
    'layout-right': 'layout right',
    'layout-bottom': 'layout bottom',
    'layout-hidden': 'layout hidden',
    sources: 'sources',
    follow: 'follow on',
    'tool-mock': 'mock',
    'tool-redirect': 'redirect',
    'tool-script': 'script',
    'tool-expose': 'expose',
    'tool-pair': 'pair',
    'tool-diff': 'diff',
    'tool-trace': 'trace',
    'tool-connect': 'connect',
    'show-capture': 'capture',
    capturing: 'capture pause',
    clear: 'capture clear',
    skip: 'skip',
    agents: 'delegate on',
  };

  it('are the commands the command bar makes', () => {
    for (const [id, input] of Object.entries(typed)) {
      expect(menuAction(id, now), id).toEqual({ kind: 'command', command: parseCommand(input).command });
    }
  });

  it('cover every item that is not a key', () => {
    const commands = MENU_IDS.filter((id) => menuAction(id, now)?.kind === 'command');
    expect(commands.sort()).toEqual(Object.keys(typed).sort());
  });

  it('flip what is on now', () => {
    expect(menuAction('capturing', { ...now, capturing: false })).toEqual({ kind: 'command', command: { kind: 'capture', action: 'resume' } });
    expect(menuAction('capturing', { ...now, capturing: null })).toBeNull();
    expect(menuAction('follow', { ...now, follow: true })).toEqual({ kind: 'command', command: { kind: 'follow', on: false } });
    expect(menuAction('agents', { ...now, agents: true })).toEqual({ kind: 'command', command: { kind: 'delegate', on: false } });
  });

  it('offer every theme of theme.ts, then following macOS', () => {
    expect(menuThemes().map((t) => t.id)).toEqual([...THEMES.map((t) => t.id), 'system']);
    for (const theme of menuThemes()) {
      expect(menuAction(`${THEME_ITEM_PREFIX}${theme.id}`, now)).toEqual({ kind: 'command', command: parseCommand(`theme ${theme.id}`).command });
    }
  });
});

describe('menu keys', () => {
  it('play back the very key the menu shows for them', () => {
    const accelerators = rustAccelerators();
    for (const id of MENU_IDS) {
      const action = menuAction(id, now);
      if (action?.kind !== 'key') continue;
      expect(accelerators.get(id), id).toBe(`CmdOrCtrl+${action.key.toUpperCase()}`);
    }
  });

  it('leave the keys of text editing to the fields', () => {
    const taken = [...rustAccelerators().values()];
    expect(taken.length).toBeGreaterThan(10);
    for (const keys of ['CmdOrCtrl+Backspace', 'CmdOrCtrl+A', 'CmdOrCtrl+Z', 'CmdOrCtrl+Left', 'CmdOrCtrl+Right']) expect(taken).not.toContain(keys);
    expect(new Set(taken).size).toBe(taken.length);
  });
});
