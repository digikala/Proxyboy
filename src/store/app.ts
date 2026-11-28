import { create } from 'zustand';
import { getBackend } from '../lib/backend';
import type { ProxyStatus, Rules, Settings } from '../lib/types';
import { useDevices } from './devices';
import { useUi } from './ui';

interface AppState {
  status: ProxyStatus | null;
  rules: Rules | null;
  settings: Settings | null;
  isMock: boolean;
  load(): Promise<void>;
  refreshStatus(): Promise<void>;
  saveRules(rules: Rules): Promise<void>;
  saveSettings(settings: Settings): Promise<void>;
  setCapturing(capturing: boolean): Promise<void>;
}

/** Whether changes made outside the window are already being followed. */
let listening = false;

export const useApp = create<AppState>((set, get) => ({
  status: null,
  rules: null,
  settings: null,
  isMock: false,

  async load() {
    const backend = await getBackend();
    const [status, rules, settings] = await Promise.all([backend.getStatus(), backend.getRules(), backend.getSettings()]);
    set({ status, rules, settings, isMock: backend.isMock });
    // An agent connected over MCP changes rules and capture too. Without this the window
    // would show stale rules, and its next save would overwrite the agent's.
    if (!listening) {
      listening = true;
      await backend.onExternalChange((change) => {
        if (change.type === 'rules') {
          set({ rules: change.rules, status: change.status });
        } else if (change.type === 'devices') {
          useDevices.setState({ list: change.list });
        } else {
          const current = get().status;
          if (current) set({ status: { ...current, capturing: change.capturing } });
        }
      });
    }
  },

  async refreshStatus() {
    const backend = await getBackend();
    set({ status: await backend.getStatus() });
  },

  async saveRules(rules) {
    const backend = await getBackend();
    // Optimistic: the dialogs edit a copy and expect the list to update at once.
    set({ rules });
    try {
      set({ status: await backend.saveRules(rules) });
    } catch (error) {
      useUi.getState().showToast(`Could not save rules: ${String(error)}`);
      set({ rules: await backend.getRules() });
    }
  },

  async saveSettings(settings) {
    const backend = await getBackend();
    try {
      const status = await backend.saveSettings(settings);
      set({ settings, status });
    } catch (error) {
      useUi.getState().showToast(`Could not save settings: ${String(error)}`);
    }
  },

  async setCapturing(capturing) {
    const backend = await getBackend();
    await backend.setCapturing(capturing);
    const status = get().status;
    if (status) set({ status: { ...status, capturing } });
  },
}));
