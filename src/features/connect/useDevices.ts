import { useCallback, useEffect, useState } from 'react';
import { create } from 'zustand';
import { getBackend } from '../../lib/backend';
import type { AndroidDevice, IosSimulator } from '../../lib/types';
import { errorText } from '../../store/update';

/** A list from the host: null while it is asked for, with the reason when asking failed (adb or Xcode missing). */
export interface Listed<T> {
  list: T[] | null;
  error: string | null;
  busy: boolean;
}

/**
 * The adb devices and booted simulators, and what was done to them while the screen was
 * open. Neither adb nor simctl can say whether a certificate was pushed or installed, so
 * that is remembered here, for as long as the app runs.
 */
export function useConnectDevices() {
  const [android, setAndroid] = useState<Listed<AndroidDevice>>({ list: null, error: null, busy: true });
  const [ios, setIos] = useState<Listed<IosSimulator>>({ list: null, error: null, busy: true });

  const refreshAndroid = useCallback(async () => {
    setAndroid((s) => ({ ...s, busy: true }));
    try {
      const list = await (await getBackend()).listAndroidDevices();
      setAndroid({ list, error: null, busy: false });
    } catch (e) {
      setAndroid({ list: null, error: errorText(e), busy: false });
    }
  }, []);

  const refreshIos = useCallback(async () => {
    setIos((s) => ({ ...s, busy: true }));
    try {
      const list = await (await getBackend()).listIosSimulators();
      setIos({ list, error: null, busy: false });
    } catch (e) {
      setIos({ list: null, error: errorText(e), busy: false });
    }
  }, []);

  useEffect(() => {
    void refreshAndroid();
    void refreshIos();
  }, [refreshAndroid, refreshIos]);

  return { android, setAndroid, refreshAndroid, ios, refreshIos };
}

/**
 * What was done to devices: certificates pushed to Android (serial → path on the device)
 * and installed on simulators (udid). Kept for as long as the app runs, across visits.
 */
export const useDone = create<{ pushed: Record<string, string>; installed: Record<string, true> }>(() => ({ pushed: {}, installed: {} }));
