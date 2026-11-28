import { create } from 'zustand';
import { getBackend } from '../lib/backend';
import type { UpdateCheck, UpdatePrefs } from '../lib/types';

export type DownloadState =
  | { status: 'idle' }
  | { status: 'downloading' }
  /** path: where the zip was saved. */
  | { status: 'done'; path: string }
  | { status: 'failed'; error: string };

interface UpdateState {
  /** Null until loaded from the host. */
  prefs: UpdatePrefs | null;
  /** Version of the running app; empty until loaded. */
  currentVersion: string;
  /** Answer of the latest check that succeeded, and the address it came from. */
  check: UpdateCheck | null;
  checkedEndpoint: string;
  /** Download of the release in `check`. Kept here so it survives closing the dialog. */
  download: DownloadState;

  load(): Promise<void>;
  /** Rejects with the host's message when the address is not usable. */
  savePrefs(prefs: UpdatePrefs): Promise<void>;
  /** Asks `endpoint` for the latest release. Rejects with a readable message. */
  checkNow(endpoint: string): Promise<UpdateCheck>;
  startDownload(): Promise<void>;
}

/** The host rejects with plain strings, the browser mock with Error objects. */
export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export const useUpdate = create<UpdateState>((set, get) => ({
  prefs: null,
  currentVersion: '',
  check: null,
  checkedEndpoint: '',
  download: { status: 'idle' },

  async load() {
    const backend = await getBackend();
    const [prefs, currentVersion] = await Promise.all([backend.getUpdatePrefs(), backend.getAppVersion()]);
    set({ prefs, currentVersion });
  },

  async savePrefs(prefs) {
    const backend = await getBackend();
    const before = get().prefs;
    const saved = await backend.saveUpdatePrefs(prefs);
    set({ prefs: saved });
    // An answer from another server says nothing about the one now configured.
    if (get().check && get().checkedEndpoint !== saved.endpoint && get().download.status !== 'downloading') {
      set({ check: null, checkedEndpoint: '', download: { status: 'idle' } });
    }
    const changed = saved.endpoint !== before?.endpoint || (saved.autoCheck && !before?.autoCheck);
    if (changed && !get().check) void automaticCheck();
  },

  async checkNow(endpoint) {
    const backend = await getBackend();
    const check = await backend.checkForUpdate(endpoint);
    const previous = get().check;
    const sameRelease = previous?.latestVersion === check.latestVersion && previous?.download?.url === check.download?.url;
    // A different release: what was downloaded, or failed, before no longer applies.
    const keepDownload = sameRelease || get().download.status === 'downloading';
    set({ check, checkedEndpoint: endpoint, ...(keepDownload ? {} : { download: { status: 'idle' } }) });
    return check;
  },

  async startDownload() {
    const { check, download } = get();
    if (!check?.download || download.status === 'downloading') return;
    set({ download: { status: 'downloading' } });
    try {
      const backend = await getBackend();
      set({ download: { status: 'done', path: await backend.downloadUpdate(check.download) } });
    } catch (error) {
      set({ download: { status: 'failed', error: errorText(error) } });
    }
  },
}));

const FIRST_CHECK_DELAY_MS = 3000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

/**
 * A check nobody asked for: it runs only with an address set and the option on, and a
 * failure goes to the log, never to the screen. The server may simply be out of reach
 * (VPN off, laptop away from the office).
 */
async function automaticCheck(): Promise<void> {
  const { prefs, checkNow } = useUpdate.getState();
  if (!prefs?.autoCheck || !prefs.endpoint) return;
  const backend = await getBackend();
  try {
    const check = await checkNow(prefs.endpoint);
    backend.log('info', check.updateAvailable ? `Update check: ${check.latestVersion} is available (running ${check.currentVersion})` : `Update check: ${check.currentVersion} is up to date`);
  } catch (error) {
    backend.log('error', `Update check failed: ${errorText(error)}`);
  }
}

let started = false;

/** Checks shortly after startup and then every six hours while the app runs. */
export function startAutomaticUpdateChecks(): void {
  if (started) return;
  started = true;
  setTimeout(() => void automaticCheck(), FIRST_CHECK_DELAY_MS);
  setInterval(() => void automaticCheck(), CHECK_INTERVAL_MS);
}
