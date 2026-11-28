import { getBackend } from './backend';
import { readStored, writeStored } from './storage';

/**
 * Every theme, in the order the picker and the command bar offer them. Each id has a
 * `:root[data-theme]` block in index.css, and index.html repeats the ids. The base is what
 * whatever only knows dark and light hears: the native window and CodeMirror.
 */
export const THEMES = [
  { id: 'dark', label: 'Dark', base: 'dark' },
  { id: 'light', label: 'Light', base: 'light' },
  { id: 'dim', label: 'Dim', base: 'dark' },
  { id: 'contrast', label: 'High contrast', base: 'dark' },
  { id: 'paper', label: 'Paper', base: 'light' },
  { id: 'tide', label: 'Tide', base: 'dark' },
] as const satisfies readonly { id: string; label: string; base: 'dark' | 'light' }[];

/** What is painted. */
export type Theme = (typeof THEMES)[number]['id'];
/** Dark or light: all the native window and the editor can be told. */
export type ThemeBase = 'dark' | 'light';
/** What the user chose: a theme, or plain dark or light as macOS has it at the moment. */
export type ThemeChoice = Theme | 'system';

export const THEME_CHOICES: readonly ThemeChoice[] = [...THEMES.map((t) => t.id), 'system'];

export function isThemeChoice(value: string | null): value is ThemeChoice {
  return THEME_CHOICES.includes(value as ThemeChoice);
}

export function themeBase(theme: Theme): ThemeBase {
  return THEMES.find((t) => t.id === theme)?.base ?? 'dark';
}

const STORAGE_NAME = 'theme';

// Asked for when needed, not at import: the command bar's parser reads THEMES from here
// and is tested without a window.
function systemIsLight(): MediaQueryList {
  return window.matchMedia('(prefers-color-scheme: light)');
}

function systemTheme(): Theme {
  return systemIsLight().matches ? 'light' : 'dark';
}

/**
 * The theme in effect. index.html sets `data-theme` on <html> before the first paint
 * (saved choice, otherwise the system's preference), so this only reads it back.
 */
export function currentTheme(): Theme {
  const painted = document.documentElement.dataset.theme ?? null;
  return isThemeChoice(painted) && painted !== 'system' ? painted : 'dark';
}

/** The saved choice. Nothing saved means the system's theme, as index.html reads it. */
export function currentThemeChoice(): ThemeChoice {
  const saved = readStored(STORAGE_NAME);
  return isThemeChoice(saved) ? saved : 'system';
}

/** Switches the page, remembers the choice, matches the native window to it, and returns what is now painted. */
export function applyThemeChoice(choice: ThemeChoice): Theme {
  const theme = choice === 'system' ? systemTheme() : choice;
  document.documentElement.dataset.theme = theme;
  writeStored(STORAGE_NAME, choice);
  syncWindowTheme(choice);
  return theme;
}

/**
 * Native parts of the window (menus of <select>, the title bar) follow the page. A window
 * held to one theme reports that theme to the page as the system's, so "system" has to
 * release it; the page then hears of the real one through `onSystemThemeChange`.
 */
export function syncWindowTheme(choice: ThemeChoice): void {
  void getBackend()
    .then((backend) => backend.setWindowTheme(choice === 'system' ? null : themeBase(choice)))
    .catch(() => undefined);
}

/**
 * Keeps the page on the system's theme while `following` says so, and reports each
 * change. Called once, by the store that holds the choice.
 */
export function onSystemThemeChange(following: () => boolean, changed: (theme: Theme) => void): void {
  systemIsLight().addEventListener('change', () => {
    if (!following()) return;
    const theme = systemTheme();
    document.documentElement.dataset.theme = theme;
    changed(theme);
  });
}
