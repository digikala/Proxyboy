import { create } from 'zustand';
import { getBackend } from '../lib/backend';
import type { DeviceList } from '../lib/types';

interface DevicesState {
  /** The pairing token and the paired devices. Null until loaded from the host. */
  list: DeviceList | null;
  load(): Promise<void>;
  /** Takes a device off the list; its next request to a paired-only port is refused. */
  remove(ip: string): Promise<void>;
  /** Makes a new pairing code. Codes shown before stop working; paired devices stay. */
  resetToken(): Promise<void>;
}

/**
 * Devices pair on their own, when they scan the code, so the list also changes without
 * the window doing anything: the app store feeds those changes in here.
 */
export const useDevices = create<DevicesState>((set) => ({
  list: null,

  async load() {
    const backend = await getBackend();
    set({ list: await backend.getDevices() });
  },

  async remove(ip) {
    const backend = await getBackend();
    set({ list: await backend.removeDevice(ip) });
  },

  async resetToken() {
    const backend = await getBackend();
    set({ list: await backend.resetPairingToken() });
  },
}));
