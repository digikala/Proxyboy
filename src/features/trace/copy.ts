import type { TraceLine } from '../../lib/types';
import { useUi } from '../../store/ui';

/** Copies `text` and says so, or says that it could not. */
export function copyText(text: string, what: string) {
  const { showToast } = useUi.getState();
  navigator.clipboard.writeText(text).then(
    () => showToast(`${what} copied`),
    () => showToast('Could not copy to the clipboard'),
  );
}

/** The whole line, as the engine has it. */
export const lineJson = (line: TraceLine) => JSON.stringify(line, null, 2);
