import { forwardRef, useImperativeHandle, useRef, useState, type ReactNode } from 'react';
import type { UpdateCheck } from '../../lib/types';
import { useUi } from '../../store/ui';
import { errorText, useUpdate } from '../../store/update';
import { Button, Checkbox, Field, Select, TextInput, cx } from '../../components/ui';
import { THEMES, type ThemeChoice } from '../../lib/theme';
import type { SettingsDraft } from './useSettingsDraft';
import { OS, THIS_MACHINE } from '../../lib/platform';

type CheckState = { status: 'idle' } | { status: 'checking' } | { status: 'done'; check: UpdateCheck } | { status: 'failed'; error: string };

const legendClass = 'float-left mb-3 w-full p-0 font-mono text-[10px] tracking-[0.08em] text-faint uppercase';
const groupClass = 'm-0 flex min-w-0 scroll-mt-5 flex-col rounded-lg border border-line bg-panel p-4';

/** Checkbox at the body size the design gives these rows; its own is 12px. */
function Option({ checked, onChange, label, title }: { checked: boolean; onChange: (checked: boolean) => void; label: string; title?: string }) {
  return (
    <div title={title} className="[&>button]:text-[13px]">
      <Checkbox checked={checked} onChange={onChange} label={label} />
    </div>
  );
}

/** The answer of "Check now". */
function CheckResult({ state, configured }: { state: CheckState; configured: boolean }) {
  if (!configured) return <p className="text-[11px] text-faint">No address: saving goes back to the built-in one.</p>;
  if (state.status === 'failed') {
    return (
      <p className="selectable text-[11px] break-words text-err" role="alert">
        {state.error}
      </p>
    );
  }
  if (state.status !== 'done') return null;
  const { check } = state;
  if (check.updateAvailable) {
    return (
      <p className="text-[11px]" role="status">
        Version {check.latestVersion} is available.{' '}
        <button type="button" className="text-wire hover:underline" onClick={() => useUi.getState().openDialog({ kind: 'update' })}>
          Show details…
        </button>
      </p>
    );
  }
  return (
    <p className="text-[11px] text-signal-fg" role="status">
      {check.latestVersion === null ? `Proxyboy ${check.currentVersion} is up to date: the server has no release yet.` : `Proxyboy ${check.currentVersion} is up to date.`}
    </p>
  );
}

export interface SettingsGroupsHandle {
  engine: HTMLElement | null;
  skip: HTMLElement | null;
}

const digits = (value: string) => Number(value.replace(/\D/g, '')) || 0;

export const SettingsGroups = forwardRef<SettingsGroupsHandle, { draft: SettingsDraft; header: ReactNode }>(function SettingsGroups({ draft, header }, ref) {
  const engine = useRef<HTMLFieldSetElement>(null);
  const skip = useRef<HTMLFieldSetElement>(null);
  useImperativeHandle(ref, () => ({ engine: engine.current, skip: skip.current }));

  const themeChoice = useUi((s) => s.themeChoice);
  const setTheme = useUi((s) => s.setTheme);
  const currentVersion = useUpdate((s) => s.currentVersion);
  const [checkState, setCheckState] = useState<CheckState>({ status: 'idle' });
  const typedEndpoint = useRef('');

  const { form, edit } = draft;
  const endpoint = form?.endpoint.trim() ?? '';
  typedEndpoint.current = endpoint;

  // Checks the address as typed, saved or not, as the old settings did.
  const checkNow = async () => {
    setCheckState({ status: 'checking' });
    let result: CheckState;
    try {
      result = { status: 'done', check: await useUpdate.getState().checkNow(endpoint) };
    } catch (error) {
      result = { status: 'failed', error: errorText(error) };
    }
    // Edited while the check ran: the answer is about an address no longer in the field.
    if (typedEndpoint.current === endpoint) setCheckState(result);
  };

  return (
    <>
      {header}
      {!form ? (
        <p className="text-faint">Loading the settings…</p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(300px,100%),1fr))] gap-4">
          <fieldset ref={engine} className={cx(groupClass, 'gap-3')}>
            <legend className={legendClass}>Engine</legend>
            <div className="flex gap-2.5">
              <Field label="Proxy port" className="w-[96px] shrink-0">
                <TextInput className="w-full" inputMode="numeric" value={form.port || ''} onChange={(e) => edit({ port: digits(e.target.value) })} />
              </Field>
              <Field label="Keep at most" className="flex-1">
                <span className="relative flex">
                  <TextInput
                    className="w-full pr-14"
                    inputMode="numeric"
                    title="Older flows are dropped when the limit is reached"
                    value={form.maxFlows || ''}
                    onChange={(e) => edit({ maxFlows: digits(e.target.value) })}
                  />
                  <span aria-hidden="true" className="pointer-events-none absolute inset-y-0 left-2.5 flex items-center font-mono text-[12px] whitespace-pre">
                    <span className="invisible">{form.maxFlows || ''}</span>
                    <span className="text-fg"> flows</span>
                  </span>
                </span>
              </Field>
            </div>
            <Option
              checked={form.allowLan}
              onChange={(allowLan) => edit({ allowLan })}
              label="Allow phones and other devices on the network"
              title={`When off, only ${THIS_MACHINE} can connect (emulators and simulators still can)`}
            />
            <Option
              checked={form.ignoreUpstreamCertErrors}
              onChange={(ignoreUpstreamCertErrors) => edit({ ignoreUpstreamCertErrors })}
              label="Ignore certificate errors of servers"
              title="For staging servers with self-signed certificates. Leave it off otherwise."
            />
            <Option
              checked={form.acceptTraceLines}
              onChange={(acceptTraceLines) => edit({ acceptTraceLines })}
              label="Accept trace lines from apps"
              title={`An app sends a trace line as one request to http://127.0.0.1:${form.port || 9090}/trace, or through the proxy. Anyone who can use the proxy can send them.`}
            />
            {draft.restarts && <p className="text-[11px] text-faint">Saving restarts the proxy: the port or network access changed.</p>}
          </fieldset>

          <fieldset ref={skip} className={cx(groupClass, 'gap-2.5')}>
            <legend className={legendClass}>Skip: hosts left encrypted</legend>
            <label className="flex flex-col gap-1.5 text-[11px] text-muted">
              One host per line, * allowed
              <textarea
                value={form.skip}
                onChange={(e) => edit({ skip: e.target.value })}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                rows={4}
                placeholder="*.apple.com"
                className="w-full resize-y rounded-[5px] border border-strong bg-field px-2.5 py-2 font-mono text-[12px] leading-[1.6] text-fg placeholder:text-faint focus:border-wire focus:outline-none"
              />
            </label>
            <p className="text-[12px] text-pretty text-muted">These pass through untouched, which keeps apps with certificate pinning working.</p>
          </fieldset>

          <fieldset className={cx(groupClass, 'gap-3')}>
            <legend className={legendClass}>Updates and look</legend>
            <Field label="Update server">
              <TextInput
                className="w-full"
                placeholder="built-in address"
                value={form.endpoint}
                onChange={(e) => {
                  edit({ endpoint: e.target.value });
                  // The answer shown belongs to the address that was checked.
                  setCheckState({ status: 'idle' });
                }}
              />
            </Field>
            <div className="flex flex-col gap-1.5">
              <div className="flex flex-wrap items-center gap-2.5">
                <div className="flex-[1_1_180px]">
                  <Option
                    checked={form.autoCheck}
                    onChange={(autoCheck) => edit({ autoCheck })}
                    label="Check automatically"
                    title="Shortly after launch and every 6 hours. A new version is announced in the status bar, never in a pop-up."
                  />
                </div>
                <Button onClick={checkNow} disabled={!endpoint || checkState.status === 'checking'}>
                  {checkState.status === 'checking' ? 'Checking…' : 'Check now'}
                </Button>
              </div>
              <p className="text-[11px] text-faint">
                Installed: <span className="selectable font-mono">Proxyboy {currentVersion || '…'}</span>
              </p>
              <CheckResult state={checkState} configured={endpoint !== ''} />
            </div>
            {/* A menu, not a segmented row: seven choices would not fit the group's width. */}
            <Field label="Theme" className="self-start">
              <Select className="w-[200px]" value={themeChoice} onChange={(e) => setTheme(e.target.value as ThemeChoice)}>
                {THEMES.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.label}
                  </option>
                ))}
                <option value="system">Match {OS}</option>
              </Select>
            </Field>
          </fieldset>
        </div>
      )}
    </>
  );
});
