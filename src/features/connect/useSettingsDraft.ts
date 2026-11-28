import { useState } from 'react';
import type { Settings } from '../../lib/types';
import { useApp } from '../../store/app';
import { useMcp } from '../../store/mcp';
import { errorText, useUpdate } from '../../store/update';

export const DEFAULT_MCP_PORT = 9191;

/**
 * Everything on Connect that applies on Save: the engine settings and the skip list
 * (one file, and saving them may restart the proxy), the update preferences (a file of
 * their own) and the port of the AI agents' endpoint (another). Numbers are 0 while
 * their field is empty.
 */
export interface SettingsForm {
  port: number;
  maxFlows: number;
  allowLan: boolean;
  ignoreUpstreamCertErrors: boolean;
  acceptTraceLines: boolean;
  /** The skip list as typed: one host per line. */
  skip: string;
  endpoint: string;
  autoCheck: boolean;
  mcpPort: number;
}

const skipLines = (text: string) =>
  text
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean);

// The old settings dialog's rules: a port in range, at least 100 flows, an agents' port
// that falls back to the default when empty.
const clampPort = (port: number) => Math.max(1, Math.min(65535, port));
const agentsPort = (port: number) => clampPort(port || DEFAULT_MCP_PORT);

function engineOf(form: SettingsForm, saved: Settings): Settings {
  return {
    ...saved,
    port: clampPort(form.port),
    maxFlows: Math.max(100, form.maxFlows),
    allowLan: form.allowLan,
    ignoreUpstreamCertErrors: form.ignoreUpstreamCertErrors,
    acceptTraceLines: form.acceptTraceLines,
    sslExclude: skipLines(form.skip),
  };
}

function sameEngine(a: Settings, b: Settings): boolean {
  return (
    a.port === b.port &&
    a.maxFlows === b.maxFlows &&
    a.allowLan === b.allowLan &&
    a.ignoreUpstreamCertErrors === b.ignoreUpstreamCertErrors &&
    a.acceptTraceLines === b.acceptTraceLines &&
    a.sslExclude.join('\n') === b.sslExclude.join('\n')
  );
}

export interface SettingsDraft {
  /** What the fields show: the draft while there is one, else what is saved. Null until the settings are loaded. */
  form: SettingsForm | null;
  edit(patch: Partial<SettingsForm>): void;
  dirty: boolean;
  /** Whether the edits would restart the proxy: a new port or network access. */
  restarts: boolean;
  saving: boolean;
  /** Why the last save did not go through, or what failed after it. */
  error: string | null;
  /** Resolves to whether everything was saved and the screen may be left. */
  save(): Promise<boolean>;
  discard(): void;
}

export function useSettingsDraft(): SettingsDraft {
  const settings = useApp((s) => s.settings);
  const updatePrefs = useUpdate((s) => s.prefs);
  const mcp = useMcp((s) => s.status);
  // Null while nothing is edited, so what is saved elsewhere (a `skip` command, an agent)
  // shows up at once instead of being hidden behind an old copy.
  const [draft, setDraft] = useState<SettingsForm | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const saved: SettingsForm | null = settings && {
    port: settings.port,
    maxFlows: settings.maxFlows,
    allowLan: settings.allowLan,
    ignoreUpstreamCertErrors: settings.ignoreUpstreamCertErrors,
    acceptTraceLines: settings.acceptTraceLines,
    skip: settings.sslExclude.join('\n'),
    endpoint: updatePrefs?.endpoint ?? '',
    autoCheck: updatePrefs?.autoCheck ?? true,
    mcpPort: mcp?.port ?? DEFAULT_MCP_PORT,
  };
  const form = draft ?? saved;

  const engineChanged = !!(draft && settings) && !sameEngine(engineOf(draft, settings), settings);
  const updateChanged = !!draft && (!updatePrefs || draft.endpoint.trim() !== updatePrefs.endpoint || draft.autoCheck !== updatePrefs.autoCheck);
  const mcpChanged = !!draft && agentsPort(draft.mcpPort) !== (mcp?.port ?? DEFAULT_MCP_PORT);
  const dirty = engineChanged || updateChanged || mcpChanged;
  const restarts = !!(draft && settings) && (clampPort(draft.port) !== settings.port || draft.allowLan !== settings.allowLan);

  const edit = (patch: Partial<SettingsForm>) => {
    setError(null);
    setDraft((current) => {
      const base = current ?? saved;
      return base && { ...base, ...patch };
    });
  };

  const save = async (): Promise<boolean> => {
    if (!draft || !settings) return true;
    setSaving(true);
    setError(null);
    try {
      // Update preferences have their own file; saving them leaves the proxy alone.
      if (updateChanged) {
        try {
          await useUpdate.getState().savePrefs({ endpoint: draft.endpoint.trim(), autoCheck: draft.autoCheck });
        } catch (e) {
          setError(errorText(e));
          return false;
        }
      }
      if (engineChanged) {
        const next = engineOf(draft, settings);
        await useApp.getState().saveSettings(next);
        // saveSettings reports its own failure in a toast and keeps the settings it had.
        if (useApp.getState().settings !== next) {
          setError('The engine settings were not saved.');
          return false;
        }
      }
      // After the proxy, so a port the proxy just gave up is free for the agents' endpoint.
      // An endpoint that failed to start is tried again, as the old settings did on Save.
      if (mcpChanged || mcp?.error) {
        try {
          const status = await useMcp.getState().savePrefs({ enabled: mcp?.enabled ?? false, port: agentsPort(draft.mcpPort) });
          if (status.error) {
            // Saved, but agents cannot connect: stay, so that is seen.
            setDraft(null);
            setError(`AI agents: ${status.error}`);
            return false;
          }
        } catch (e) {
          setError(errorText(e));
          return false;
        }
      }
      setDraft(null);
      return true;
    } finally {
      setSaving(false);
    }
  };

  const discard = () => {
    setDraft(null);
    setError(null);
  };

  return { form, edit, dirty, restarts, saving, error, save, discard };
}
