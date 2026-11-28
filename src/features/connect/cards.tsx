import { forwardRef, useState } from 'react';
import { getBackend } from '../../lib/backend';
import type { AndroidDevice, CaInfo } from '../../lib/types';
import { useApp } from '../../store/app';
import { claudeCodeCommand, useMcp } from '../../store/mcp';
import { useUi } from '../../store/ui';
import { errorText } from '../../store/update';
import { Button, Switch, TextInput, cx } from '../../components/ui';
import { CardButton, CardNote, ConnectCard, ErrorLine, copyText } from './parts';
import { useDone, type Listed } from './useDevices';
import { DEFAULT_MCP_PORT, type SettingsDraft } from './useSettingsDraft';
import { IS_WINDOWS, OS, THIS_MACHINE, THIS_MACHINE_TITLE } from '../../lib/platform';

/**
 * The page the engine serves the root certificate on, for a phone whose traffic goes
 * through the proxy.
 */
export const CERTIFICATE_PAGE = 'http://proxyboy.gate/cert';

const NETWORK_SECURITY_CONFIG = `<!-- res/xml/network_security_config.xml -->
<network-security-config>
  <debug-overrides>
    <trust-anchors>
      <certificates src="user" />
      <certificates src="system" />
    </trust-anchors>
  </debug-overrides>
</network-security-config>

<!-- AndroidManifest.xml -->
<application android:networkSecurityConfig="@xml/network_security_config" ...>`;

const Mono = ({ children }: { children: string | number }) => <span className="selectable font-mono text-fg">{children}</span>;

// ---------------------------------------------------------------- This Mac

export const MacCard = forwardRef<HTMLHeadingElement, { ca: CaInfo | null; caError: string | null; setCa: (ca: CaInfo) => void }>(function MacCard({ ca, caError, setCa }, ref) {
  const systemProxy = useApp((s) => s.status?.systemProxyEnabled ?? false);
  const [trusting, setTrusting] = useState(false);
  const [switching, setSwitching] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const trust = async () => {
    setTrusting(true);
    setError(null);
    try {
      setCa(await (await getBackend()).installCaOnMac());
      useUi.getState().showToast('Certificate installed and trusted');
    } catch (e) {
      setError(errorText(e));
    } finally {
      setTrusting(false);
    }
  };

  const reveal = async () => {
    try {
      await (await getBackend()).revealCa();
    } catch (e) {
      setError(errorText(e));
    }
  };

  const setSystemProxy = async (enabled: boolean) => {
    setSwitching(true);
    setError(null);
    try {
      useApp.setState({ status: await (await getBackend()).setSystemProxy(enabled) });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSwitching(false);
    }
  };

  return (
    <ConnectCard ref={ref} title={THIS_MACHINE_TITLE}>
      <div className="flex flex-col gap-1.5">
        <div className="flex items-center gap-2.5">
          <span className={cx('h-2 w-2 shrink-0 rounded-full', !ca ? 'bg-faint' : ca.trustedOnMac ? 'bg-signal-dot' : 'bg-warn')} />
          <span className="min-w-0 flex-1">{!ca ? (caError ? 'Could not read the root certificate' : 'Checking the root certificate…') : ca.trustedOnMac ? 'Root certificate is trusted' : 'Root certificate is not trusted yet'}</span>
          {ca && !ca.trustedOnMac && (
            <Button size="sm" onClick={trust} disabled={trusting}>
              {trusting ? 'Trusting…' : 'Trust it'}
            </Button>
          )}
          <CardButton onClick={reveal} disabled={!ca}>
            Show file
          </CardButton>
        </div>
        {ca && (
          <div className="selectable flex flex-col gap-0.5 pl-[18px] font-mono text-[11px] text-faint">
            <span>
              {ca.commonName} · valid until {ca.notAfter}
            </span>
            <span className="break-all">SHA-256 {ca.fingerprint}</span>
          </div>
        )}
        {ca && !ca.trustedOnMac && <div className="pl-[18px] text-[11px] text-faint">{IS_WINDOWS ? 'Windows asks you to confirm before it adds a root certificate.' : 'macOS asks for your password to change trust settings.'}</div>}
        {caError && <ErrorLine>{caError}</ErrorLine>}
      </div>
      <div className="flex flex-col gap-1">
        <div className="flex items-center gap-2.5">
          <Switch checked={systemProxy} onChange={setSystemProxy} disabled={switching} label={`Use Proxyboy as the ${OS} proxy`} />
          <span className="flex-1">{OS} sends HTTP and HTTPS through Proxyboy</span>
        </div>
        <div className="pl-[38px] text-[11px] text-faint">The proxy settings it had come back when you switch this off or quit.</div>
      </div>
      {error && <ErrorLine>{error}</ErrorLine>}
      <CardNote>The certificate and its key are made on first launch and never leave {THIS_MACHINE}.</CardNote>
    </ConnectCard>
  );
});

// ---------------------------------------------------------------- Android

function AndroidRow({ device, onList, address }: { device: AndroidDevice; onList: (list: AndroidDevice[]) => void; address: string }) {
  const pushed = useDone((s) => s.pushed[device.serial]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ready = device.state === 'device';

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const toggleProxy = () => run(async () => onList(await (await getBackend()).setAndroidProxy(device.serial, !device.proxy)));
  const push = () =>
    run(async () => {
      const path = await (await getBackend()).installCaOnAndroid(device.serial);
      useDone.setState((s) => ({ pushed: { ...s.pushed, [device.serial]: path } }));
    });

  const name = device.model && device.model !== device.serial ? device.model : null;
  return (
    <div className="flex flex-col gap-1.5 rounded-md border border-line p-2.5">
      <div className="font-mono text-[12px] [overflow-wrap:anywhere]">
        {name ?? device.serial}
        {name && <span className="text-muted"> · {device.serial}</span>}
      </div>
      {!ready ? (
        <div className="text-[11px] text-warn">Not ready: {device.state}. Unlock the device and allow USB debugging, then refresh.</div>
      ) : (
        <div className="flex gap-1.5">
          {device.proxy ? (
            // Done, so it wears the signal outline; pointing at it offers the undo.
            <CardButton variant="signal" className="group flex-1" disabled={busy} onClick={toggleProxy} aria-label={`Proxy set to ${device.proxy}. Clear it`} title={`Proxy ${device.proxy}. Click to clear it.`}>
              <span className="group-hover:hidden group-focus-visible:hidden">Proxy set</span>
              <span className="hidden group-hover:inline group-focus-visible:inline">Clear proxy</span>
            </CardButton>
          ) : (
            <CardButton className="flex-1" disabled={busy} onClick={toggleProxy} title={`Points the device at ${address}`}>
              Set proxy
            </CardButton>
          )}
          <CardButton variant={pushed ? 'signal' : 'ghost'} className="flex-1" disabled={busy} onClick={push} title={pushed ? 'Push it again' : undefined}>
            {pushed ? 'Certificate pushed' : 'Push certificate'}
          </CardButton>
        </div>
      )}
      {pushed && ready && (
        <div className="text-[11px] text-faint">
          Copied to <Mono>{pushed}</Mono>. On the device, choose Install a certificate → CA certificate and pick it.
        </div>
      )}
      {error && <ErrorLine>{error}</ErrorLine>}
    </div>
  );
}

export const AndroidCard = forwardRef<HTMLHeadingElement, { android: Listed<AndroidDevice>; onList: (list: AndroidDevice[]) => void; refresh: () => void; address: string; port: number }>(function AndroidCard(
  { android, onList, refresh, address, port },
  ref,
) {
  return (
    <ConnectCard
      ref={ref}
      title="Android"
      aside="over adb"
      action={
        <CardButton onClick={refresh} disabled={android.busy}>
          Refresh
        </CardButton>
      }
    >
      {android.error ? (
        <ErrorLine>{android.error}</ErrorLine>
      ) : android.list === null ? (
        <p className="text-[12px] text-faint">Looking for devices…</p>
      ) : android.list.length === 0 ? (
        <p className="text-[12px] text-faint">No device found. Start an emulator or connect a device with USB debugging on.</p>
      ) : (
        android.list.map((device) => <AndroidRow key={device.serial} device={device} onList={onList} address={address} />)
      )}
      <p className="text-[11px] text-faint">
        By hand: Wi-Fi proxy <Mono>{address}</Mono> on a device, or <Mono>10.0.2.2</Mono> port <Mono>{port}</Mono> on an emulator.
      </p>
      <CardNote>
        Apps trust it only if they opt in, usually in debug builds.{' '}
        <button type="button" className="text-fg underline hover:text-wire" onClick={() => copyText(NETWORK_SECURITY_CONFIG, 'Snippet copied: add it to your debug build')}>
          Copy the network_security_config snippet
        </button>
      </CardNote>
    </ConnectCard>
  );
});

// ---------------------------------------------------------------- iOS

export const IosCard = forwardRef<HTMLHeadingElement, { ios: Listed<{ udid: string; name: string; runtime: string }>; refresh: () => void; ip: string; port: number; commonName: string }>(function IosCard(
  { ios, refresh, ip, port, commonName },
  ref,
) {
  const installed = useDone((s) => s.installed);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const install = async (udid: string, name: string) => {
    setBusy(udid);
    setError(null);
    try {
      await (await getBackend()).installCaOnIosSimulator(udid);
      useDone.setState((s) => ({ installed: { ...s.installed, [udid]: true } }));
      useUi.getState().showToast(`Certificate installed on ${name}`);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <ConnectCard
      ref={ref}
      title="iOS"
      aside="simulators"
      action={
        <CardButton onClick={refresh} disabled={ios.busy}>
          Refresh
        </CardButton>
      }
    >
      {ios.error ? (
        <ErrorLine>{ios.error}</ErrorLine>
      ) : IS_WINDOWS ? (
        <p className="text-[12px] text-faint">iOS simulators run only on a Mac. A real iPhone or iPad connects the same way from here.</p>
      ) : ios.list === null ? (
        <p className="text-[12px] text-faint">Looking for booted simulators…</p>
      ) : ios.list.length === 0 ? (
        <p className="text-[12px] text-faint">No booted simulator. Start one from Xcode and refresh.</p>
      ) : (
        <>
          {ios.list.map((sim) => (
            <div key={sim.udid} className="flex items-center gap-2 rounded-md border border-line p-2.5">
              <span className="min-w-0 flex-1 font-mono text-[12px] [overflow-wrap:anywhere]">
                {sim.name} <span className="text-muted">· {sim.runtime}</span>
              </span>
              <CardButton variant={installed[sim.udid] ? 'signal' : 'ghost'} disabled={busy === sim.udid} onClick={() => install(sim.udid, sim.name)} title={installed[sim.udid] ? 'Install it again' : undefined}>
                {installed[sim.udid] ? 'Certificate installed' : 'Install certificate'}
              </CardButton>
            </div>
          ))}
          <p className="text-[11px] text-faint">Simulators use this Mac's network: switch on the system proxy under This Mac.</p>
        </>
      )}
      {error && <ErrorLine>{error}</ErrorLine>}
      <div className="mt-auto flex flex-col gap-1.5 text-[12px] text-muted">
        <p>A real iPhone or iPad:</p>
        <ol className="flex list-decimal flex-col gap-1 pl-[18px] text-pretty marker:font-mono marker:text-[11px] marker:text-faint">
          <li>Join the same Wi-Fi network as {THIS_MACHINE}.</li>
          <li>
            Settings → Wi-Fi → (i) → Configure Proxy → Manual: server <Mono>{ip}</Mono>, port <Mono>{port}</Mono>.
          </li>
          <li>
            Open <Mono>{CERTIFICATE_PAGE}</Mono> in Safari and allow the profile download.
          </li>
          <li>Settings → General → VPN &amp; Device Management: install the {commonName} profile.</li>
          <li>Settings → General → About → Certificate Trust Settings: switch on full trust for {commonName}.</li>
        </ol>
      </div>
    </ConnectCard>
  );
});

// ---------------------------------------------------------------- AI agents

export const AgentsCard = forwardRef<HTMLHeadingElement, { draft: SettingsDraft }>(function AgentsCard({ draft }, ref) {
  const mcp = useMcp((s) => s.status);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const port = mcp?.port ?? DEFAULT_MCP_PORT;
  const url = mcp?.url ?? `http://127.0.0.1:${port}/mcp`;
  const typedPort = draft.form?.mcpPort ?? port;
  const portEdited = (typedPort || DEFAULT_MCP_PORT) !== port;

  // The switch applies at once, as `delegate on` does; the port waits for Save with the
  // other settings, because a port is typed a digit at a time.
  const apply = async (enabled: boolean) => {
    setBusy(true);
    setError(null);
    try {
      await useMcp.getState().savePrefs({ enabled, port });
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <ConnectCard ref={ref} title="AI agents" aside="delegate · MCP">
      <div className="flex items-center gap-2.5">
        <Switch checked={mcp?.enabled ?? false} onChange={apply} disabled={busy || !mcp} label={`Let AI agents on ${THIS_MACHINE} connect`} />
        <span className="min-w-0 flex-1">Let AI agents on {THIS_MACHINE} connect</span>
      </div>
      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
        <label className="flex items-center gap-2 text-[11px] text-muted">
          Port
          <TextInput
            small
            className="w-[64px]"
            inputMode="numeric"
            value={typedPort || ''}
            placeholder={String(DEFAULT_MCP_PORT)}
            onChange={(e) => draft.edit({ mcpPort: Number(e.target.value.replace(/\D/g, '')) || 0 })}
          />
        </label>
        {portEdited && <span className="text-[11px] text-faint">Moves to port {typedPort || DEFAULT_MCP_PORT} when you save the settings.</span>}
      </div>
      {mcp?.enabled && mcp.error && (
        <div className="flex items-start gap-2">
          <ErrorLine>Not running: {mcp.error}</ErrorLine>
          <CardButton className="ml-auto" disabled={busy} onClick={() => apply(true)}>
            Try again
          </CardButton>
        </div>
      )}
      {error && <ErrorLine>{error}</ErrorLine>}
      <div className="flex items-center gap-2">
        <span className="selectable min-w-0 flex-1 font-mono text-[12px] [overflow-wrap:anywhere]">{url}</span>
        <CardButton aria-label="Copy the address" onClick={() => copyText(url, 'Address copied')}>
          Copy
        </CardButton>
      </div>
      <div className="flex items-start gap-2">
        <span className="selectable min-w-0 flex-1 font-mono text-[11px] text-muted [overflow-wrap:anywhere]">{claudeCodeCommand(url)}</span>
        <CardButton aria-label="Copy the Claude Code command" onClick={() => copyText(claudeCodeCommand(url), 'Command copied: run it in a terminal')}>
          Copy
        </CardButton>
      </div>
      <CardNote>Agents can read captured traffic and manage rules. There is no password: while this is on, any program running as you can use it.</CardNote>
    </ConnectCard>
  );
});
