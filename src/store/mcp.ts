import { create } from 'zustand';
import { getBackend } from '../lib/backend';
import type { McpPrefs, McpStatus } from '../lib/types';

interface McpState {
  /** The saved preferences and whether the endpoint runs. Null until loaded from the host. */
  status: McpStatus | null;
  load(): Promise<void>;
  /**
   * Saves the preferences; the host starts or stops the endpoint to match. Resolves to the
   * new status, whose `error` says when the port could not be opened. Rejects with the
   * host's message when the preferences themselves are not usable.
   */
  savePrefs(prefs: McpPrefs): Promise<McpStatus>;
}

export const useMcp = create<McpState>((set) => ({
  status: null,

  async load() {
    const backend = await getBackend();
    set({ status: await backend.getMcpStatus() });
  },

  async savePrefs(prefs) {
    const backend = await getBackend();
    const status = await backend.saveMcpPrefs(prefs);
    set({ status });
    return status;
  },
}));

/** The command that adds the endpoint to Claude Code; other agents take the address alone. */
export function claudeCodeCommand(url: string): string {
  return `claude mcp add --transport http proxyboy ${url}`;
}
