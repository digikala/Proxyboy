import { useCallback, useEffect, useState } from 'react';
import { useUi } from '../../store/ui';

/**
 * For a screen that holds unsaved edits and is not a rule screen (those have
 * `useRuleEditor`): while `dirty`, whatever would leave the screen waits. `pending` says
 * that something is waiting, so the screen shows Save, Discard, Stay (`UnsavedBar`).
 * Once the edits are saved or dropped, `settle(true)` lets it go on; `settle(false)` stays.
 */
export function useLeaveGuard(dirty: boolean): { pending: boolean; settle: (leave: boolean) => void } {
  const [waiting, setWaiting] = useState<(() => void) | null>(null);

  useEffect(() => {
    if (!dirty) return;
    useUi.getState().setLeaveGuard((proceed) => setWaiting(() => proceed));
    return () => useUi.getState().setLeaveGuard(null);
  }, [dirty]);

  const settle = useCallback(
    (leave: boolean) => {
      const act = waiting;
      setWaiting(null);
      if (leave) act?.();
    },
    [waiting],
  );
  return { pending: waiting !== null, settle };
}
