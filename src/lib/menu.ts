// The menu bar's items, by the ids src-tauri/src/menu.rs gives them: what each one does.
// Pure, like the command bar's language, so it is tested on its own (menu.test.ts).
// Wiring it to the stores is features/menu.ts.

import type { Command } from './command';
import { THEMES, type ThemeChoice } from './theme';
import { OS } from './platform';

/** What the menu shows that can change. Mirrors `MenuState` in src-tauri/src/menu.rs. */
export interface MenuState {
  /** Null until the proxy's status is known. */
  capturing: boolean | null;
  theme: ThemeChoice;
  /** The Theme submenu, in order; the menu bar builds its items from this. */
  themes: { id: ThemeChoice; label: string }[];
  layout: 'right' | 'bottom' | 'hidden';
  sources: boolean;
  follow: boolean;
  /** Whether AI agents may connect. */
  agents: boolean;
}

/** What an item that flips something needs to know of what is on now. */
export type MenuContext = Pick<MenuState, 'capturing' | 'follow' | 'agents'>;

/**
 * What choosing an item does: a command of the command bar, or a key the web view
 * already handles, played back to where the focus is. A key is played back rather than
 * redone here because what it does depends on that place (⌘F in a code view searches
 * the code), and so that the key and the menu item cannot drift apart.
 */
export type MenuAction = { kind: 'command'; command: Command } | { kind: 'key'; key: string };

/** A theme item's id is this and the theme's id (`THEME_PREFIX` in menu.rs). */
export const THEME_ITEM_PREFIX = 'theme:';

/** The Theme submenu: every theme of theme.ts, then following macOS. */
export function menuThemes(): MenuState['themes'] {
  return [...THEMES.map((t) => ({ id: t.id, label: t.label })), { id: 'system', label: `Match ${OS}` }];
}

const command = (c: Command): MenuAction => ({ kind: 'command', command: c });
const key = (k: string): MenuAction => ({ kind: 'key', key: k });

const ITEMS: Record<string, (now: MenuContext) => MenuAction | null> = {
  settings: () => key(','),
  update: () => command({ kind: 'update' }),
  'new-rule': () => key('n'),
  save: () => key('s'),
  find: () => key('f'),
  'command-bar': () => key('k'),
  'layout-right': () => command({ kind: 'layout', layout: 'right' }),
  'layout-bottom': () => command({ kind: 'layout', layout: 'bottom' }),
  'layout-hidden': () => command({ kind: 'layout', layout: 'hidden' }),
  sources: () => command({ kind: 'sources' }),
  follow: (now) => command({ kind: 'follow', on: !now.follow }),
  'tool-mock': () => command({ kind: 'mock', url: null, path: null }),
  'tool-redirect': () => command({ kind: 'redirect', url: null, to: null }),
  'tool-script': () => command({ kind: 'script', url: null }),
  'tool-expose': () => command({ kind: 'expose', port: null, host: null, hostPort: null }),
  'tool-pair': () => command({ kind: 'pair', port: null }),
  'tool-diff': () => command({ kind: 'diff', a: null, b: null }),
  'tool-trace': () => command({ kind: 'trace', text: '' }),
  'tool-connect': () => command({ kind: 'connect', card: null }),
  'show-capture': () => command({ kind: 'capture', action: 'show' }),
  // Before the status is known there is nothing to flip; the menu has the item disabled then.
  capturing: (now) => (now.capturing === null ? null : command({ kind: 'capture', action: now.capturing ? 'pause' : 'resume' })),
  clear: () => command({ kind: 'capture', action: 'clear' }),
  skip: () => command({ kind: 'skip', host: null }),
  agents: (now) => command({ kind: 'delegate', on: !now.agents }),
};

/** Every fixed id; the theme items come on top, one per theme. */
export const MENU_IDS: readonly string[] = Object.keys(ITEMS);

/** What the item with this id does now, or null for an id this window does not know. */
export function menuAction(id: string, now: MenuContext): MenuAction | null {
  if (id.startsWith(THEME_ITEM_PREFIX)) {
    const theme = menuThemes().find((t) => t.id === id.slice(THEME_ITEM_PREFIX.length));
    return theme ? command({ kind: 'theme', theme: theme.id }) : null;
  }
  return Object.hasOwn(ITEMS, id) ? ITEMS[id](now) : null;
}
