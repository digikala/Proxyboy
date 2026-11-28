import { useEffect, useRef, useState } from 'react';
import { getBackend } from '../../lib/backend';
import type { CaInfo } from '../../lib/types';
import { useApp } from '../../store/app';
import { useUi, type ConnectPart } from '../../store/ui';
import { errorText } from '../../store/update';
import { StatusBar } from '../../components/StatusBar';
import { Button, Kbd } from '../../components/ui';
import { UnsavedBar } from '../rules/RuleScreen';
import { useLeaveGuard } from '../rules/useLeaveGuard';
import { AgentsCard, AndroidCard, IosCard, MacCard } from './cards';
import { ErrorLine } from './parts';
import { SettingsGroups, type SettingsGroupsHandle } from './SettingsGroups';
import { useConnectDevices, useDone } from './useDevices';
import { useSettingsDraft } from './useSettingsDraft';

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/**
 * Connect: how to point this Mac, phones, simulators and AI agents at Proxyboy, and the
 * settings. The cards act at once; the settings apply on Save.
 */
export function ConnectScreen() {
  const status = useApp((s) => s.status);
  const setView = useUi((s) => s.setView);
  const setCommandOpen = useUi((s) => s.setCommandOpen);
  const openConnect = useUi((s) => s.openConnect);
  const focus = useUi((s) => s.connectFocus);

  const [ca, setCa] = useState<CaInfo | null>(null);
  const [caError, setCaError] = useState<string | null>(null);
  useEffect(() => {
    void getBackend()
      .then((b) => b.getCaInfo())
      .then(setCa, (e) => setCaError(errorText(e)));
  }, []);

  const devices = useConnectDevices();
  const installed = useDone((s) => s.installed);
  const draft = useSettingsDraft();
  const { pending, settle } = useLeaveGuard(draft.dirty);

  const port = status?.port ?? 9090;
  const ip = status?.addresses[0] ?? '127.0.0.1';
  const address = `${ip}:${port}`;

  // ⌘S saves the settings from anywhere on the screen.
  const save = useRef(draft.save);
  save.current = draft.save;
  const dirty = useRef(draft.dirty);
  dirty.current = draft.dirty;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !(e.metaKey || e.ctrlKey) || e.altKey || e.key !== 's') return;
      if (useUi.getState().dialog !== null || useUi.getState().commandOpen) return;
      e.preventDefault();
      if (dirty.current) void save.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const onChoice = async (choice: 'save' | 'discard' | 'stay') => {
    if (choice === 'stay') return settle(false);
    if (choice === 'discard') {
      draft.discard();
      return settle(true);
    }
    settle(await draft.save());
  };

  // Brought into view and focus when the screen is asked for a part, and on arrival.
  const mac = useRef<HTMLHeadingElement>(null);
  const android = useRef<HTMLHeadingElement>(null);
  const ios = useRef<HTMLHeadingElement>(null);
  const agents = useRef<HTMLHeadingElement>(null);
  const settingsHeading = useRef<HTMLHeadingElement>(null);
  const groups = useRef<SettingsGroupsHandle>(null);
  const settingsLoaded = draft.form !== null;
  useEffect(() => {
    const part: ConnectPart | null = focus.part;
    if (part === null) return;
    const cards = { mac, android, ios, agents } as const;
    let target: HTMLElement | null = null;
    let into: HTMLElement | null = null;
    if (part !== 'settings' && part !== 'skip') {
      target = cards[part].current;
      into = target?.closest('section') ?? null;
    } else if (part === 'settings') {
      target = settingsHeading.current;
      into = target;
    } else if (part === 'skip') {
      into = groups.current?.skip ?? null;
      target = into?.querySelector('textarea') ?? null;
    }
    into?.scrollIntoView({ block: 'start', behavior: 'instant' as ScrollBehavior });
    target?.focus({ preventScroll: true });
    // Settings and Skip exist once the settings are loaded, so this runs again then.
  }, [focus.seq, focus.part, settingsLoaded]);

  const setUp = (devices.android.list ?? []).filter((d) => d.state === 'device' && d.proxy).length + (devices.ios.list ?? []).filter((s) => installed[s.udid]).length;
  const systemProxy = status?.systemProxyEnabled ?? false;
  const summary = [
    ca ? (ca.trustedOnMac ? 'certificate trusted' : 'certificate not trusted') : null,
    // When it is on, the status bar says so itself, in signal.
    systemProxy ? null : 'system proxy off',
    `${plural(setUp, 'device', 'devices')} set up`,
  ]
    .filter(Boolean)
    .join(' · ');

  return (
    <>
      <main className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto px-6 py-5">
        {pending && (
          <div className="sticky top-0 z-10 -mb-1">
            <UnsavedBar noun="screen" onChoice={(c) => void onChoice(c)} />
          </div>
        )}
        <div className="flex flex-wrap items-baseline gap-3">
          <h1 className="text-[17px] font-semibold">Connect</h1>
          <p className="text-muted">
            Point something at <span className="selectable">{address}</span> and let it trust the certificate.
          </p>
        </div>

        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(300px,100%),1fr))] gap-4">
          <MacCard ref={mac} ca={ca} caError={caError} setCa={setCa} />
          <AndroidCard ref={android} android={devices.android} onList={(list) => devices.setAndroid({ list, error: null, busy: false })} refresh={() => void devices.refreshAndroid()} address={address} port={port} />
          <IosCard ref={ios} ios={devices.ios} refresh={() => void devices.refreshIos()} ip={ip} port={port} commonName={ca?.commonName ?? 'the Proxyboy CA'} />
          <AgentsCard ref={agents} draft={draft} />
        </div>

        <SettingsGroups
          ref={groups}
          draft={draft}
          header={
            <div className="flex scroll-mt-5 flex-wrap items-center gap-3 pt-1">
              <h2 ref={settingsHeading} tabIndex={-1} className="scroll-mt-5 text-[17px] font-semibold focus:outline-none">
                Settings
              </h2>
              {draft.dirty && <span className="font-mono text-[11px] text-faint">unsaved</span>}
              {draft.error && (
                <div className="min-w-0 flex-[1_1_240px]">
                  <ErrorLine>{draft.error}</ErrorLine>
                </div>
              )}
              {draft.dirty && (
                <span className="ml-auto flex gap-2">
                  <Button variant="ghost" onClick={draft.discard} disabled={draft.saving}>
                    Discard
                  </Button>
                  <Button onClick={() => void draft.save()} disabled={draft.saving} className="gap-[7px]">
                    {draft.saving ? 'Saving…' : 'Save'} <Kbd bare>⌘S</Kbd>
                  </Button>
                </span>
              )}
            </div>
          }
        />
      </main>
      <StatusBar
        hints={[
          { keys: '⌘K', does: 'command', onClick: () => setCommandOpen(true) },
          { keys: '⌘,', does: 'settings', onClick: () => openConnect('settings') },
          { keys: 'esc', does: 'capture', onClick: () => setView('capture') },
        ]}
      >
        {summary}
      </StatusBar>
    </>
  );
}
