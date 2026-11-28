// Settings the UI keeps in the webview's localStorage, under `proxyboy.<name>`.
// index.html reads the theme itself, which it needs before this module loads.

const PREFIX = 'proxyboy.';

function defaultStorage(): Storage | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** The stored value, or null when nothing is stored or storage is unavailable. */
export function readStored(name: string, storage: Storage | null = defaultStorage()): string | null {
  if (!storage) return null;
  try {
    return storage.getItem(PREFIX + name);
  } catch {
    return null;
  }
}

/** Stores a value under its key. Does nothing when storage is unavailable. */
export function writeStored(name: string, value: string, storage: Storage | null = defaultStorage()): void {
  if (!storage) return;
  try {
    storage.setItem(PREFIX + name, value);
  } catch {
    // Settings are a convenience; the app works without saving them.
  }
}
