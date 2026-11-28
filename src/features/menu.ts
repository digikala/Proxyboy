// Connects the menu bar to the app: reports what its check marks and labels show, and
// runs its items the way the command bar or the keyboard would.

import { getBackend } from '../lib/backend';
import { menuAction, menuThemes, type MenuContext, type MenuState } from '../lib/menu';
import { useApp } from '../store/app';
import { useMcp } from '../store/mcp';
import { useUi } from '../store/ui';
import { runCommand } from './commands';

function menuState(): MenuState {
  const ui = useUi.getState();
  return {
    capturing: useApp.getState().status?.capturing ?? null,
    theme: ui.themeChoice,
    themes: menuThemes(),
    layout: ui.detailLayout,
    sources: ui.sourcesVisible,
    follow: ui.follow,
    agents: useMcp.getState().status?.enabled ?? false,
  };
}

// The last ⌘-key the web view itself was given. Which of the web view and the menu gets
// a key first is up to WebKit; when the page had it, its handlers have already acted on it.
let lastPress: { key: string; at: number } | null = null;
const SAME_PRESS_MS = 400;

function playBack(key: string): void {
  if (lastPress && lastPress.key === key && performance.now() - lastPress.at < SAME_PRESS_MS) return;
  const target = document.activeElement instanceof HTMLElement ? document.activeElement : document.body;
  target.dispatchEvent(new KeyboardEvent('keydown', { key, metaKey: true, bubbles: true, cancelable: true }));
}

function choose(id: string): void {
  const ui = useUi.getState();
  // The update dialog is modal; the menu waits for it like the keys do.
  if (ui.dialog !== null) return;
  const now: MenuContext = menuState();
  const action = menuAction(id, now);
  if (!action) return;
  if (action.kind === 'key') return playBack(action.key);
  // What the item opens is not for the command bar's line, so it does not stay over it.
  if (ui.commandOpen) ui.setCommandOpen(false);
  void runCommand(action.command);
}

let started = false;

/** Called once at startup. */
export function startMenu(): void {
  if (started) return;
  started = true;

  window.addEventListener(
    'keydown',
    (e) => {
      if (e.isTrusted && (e.metaKey || e.ctrlKey)) lastPress = { key: e.key.toLowerCase(), at: performance.now() };
    },
    { capture: true },
  );

  let sent = '';
  const report = () => {
    const state = menuState();
    const text = JSON.stringify(state);
    if (text === sent) return;
    sent = text;
    void getBackend()
      .then((backend) => backend.setMenuState(state))
      .catch((error) => console.error('Could not update the menu bar', error));
  };
  // An agent's changes (capturing-changed) land in these stores too, so the menu follows them.
  useUi.subscribe(report);
  useApp.subscribe(report);
  useMcp.subscribe(report);
  report();

  void getBackend().then((backend) => backend.onMenu(choose));
}
