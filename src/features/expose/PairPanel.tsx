import { useEffect, useRef, useState } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { Copy } from 'lucide-react';
import { Button, Caption, Field, IconButton, Select, Tag, TextInput, cx } from '../../components/ui';
import { networkName, recommendedNetwork, scanHint } from '../../lib/networks';
import { endpointUrl, pairingUrl } from '../../lib/pairing';
import type { ExposedPort } from '../../lib/types';
import { useApp } from '../../store/app';
import { useDevices } from '../../store/devices';
import { useUi } from '../../store/ui';
import { newExposedPort } from '../drafts';
import type { RuleEditor } from '../rules/useRuleEditor';
import { freePort, reachLine } from './exposeParts';
import { THIS_MACHINE, THIS_MACHINE_TITLE } from '../../lib/platform';

function copy(text: string, what: string) {
  const { showToast } = useUi.getState();
  void navigator.clipboard.writeText(text).then(
    () => showToast(`Copied ${what}`),
    () => showToast('Could not copy to the clipboard'),
  );
}

function run(action: Promise<void>, failure: string) {
  void action.catch((error) => useUi.getState().showToast(`${failure}: ${String(error)}`));
}

/** The paired devices, each with Remove. Devices are paired with the Mac, not with one port, so the list is the same for every port. */
function Paired() {
  const list = useDevices((s) => s.list);
  const remove = useDevices((s) => s.remove);
  return (
    <div className="flex flex-col gap-1.5 border-t border-line pt-3">
      <Caption>Paired</Caption>
      {list && list.devices.length > 0 ? (
        list.devices.map((device) => (
          <div key={device.ip} className="flex h-[30px] items-center gap-2 font-mono text-[12px]" title={`${device.name || 'No name'}, paired ${new Date(device.pairedAt).toLocaleString()}`}>
            <span className="shrink-0">{device.ip}</span>
            <span className="min-w-0 flex-1 truncate text-muted">· {device.name || <span className="text-faint">no name</span>}</span>
            <Button size="xs" variant="ghost" aria-label={`Remove ${device.name || device.ip}`} onClick={() => run(remove(device.ip), 'Could not remove the device')}>
              Remove
            </Button>
          </div>
        ))
      ) : (
        <p className="text-[12px] text-faint">No device has paired yet. {THIS_MACHINE_TITLE} never needs to.</p>
      )}
    </div>
  );
}

/** Why there is no code to show for a port, or null when there is one. */
function useProblem(rule: ExposedPort, address: string): { text: string; settings?: boolean } | null {
  const allowLan = useApp((s) => s.settings?.allowLan ?? true);
  const toolEnabled = useApp((s) => s.rules?.exposedPortsEnabled ?? false);
  const listener = useApp((s) => s.status?.exposedListeners.find((l) => l.ruleId === rule.id));
  const list = useDevices((s) => s.list);
  if (!allowLan) return { text: `Other devices cannot reach ${THIS_MACHINE}. Allow phones and other devices to connect in Settings.`, settings: true };
  if (!toolEnabled) return { text: 'Exposed ports are switched off, so nothing listens on this port. Switch them on at the top of the list.' };
  if (!rule.enabled) return { text: 'This port is switched off, so nothing listens on it. Switch it on in the list.' };
  if (listener?.error) return { text: `The port is not open: ${listener.error}.` };
  if (!address.trim()) return { text: `Enter the address of ${THIS_MACHINE} on the network the device is on.` };
  if (!list) return { text: 'Loading the pairing code…' };
  return null;
}

/** The choice of network that stands for an address typed by hand. */
const OTHER = 'other';

/** The code, its address and what goes with it, for a port that only paired devices may use. */
function PairCode({ rule, ports, onPick }: { rule: ExposedPort; ports: ExposedPort[]; onPick: (id: string) => void }) {
  const networks = useApp((s) => s.status?.networks) ?? [];
  const list = useDevices((s) => s.list);
  const resetToken = useDevices((s) => s.resetToken);
  const openConnect = useUi((s) => s.openConnect);
  // The code holds one of this Mac's addresses, and only a device on that network can
  // use it: with a VPN up a phone on the Wi-Fi cannot reach the VPN address. The engine
  // lists the likeliest network first; another one, or an address typed by hand, can be picked.
  const [picked, setPicked] = useState<string | null>(null);
  const [typed, setTyped] = useState('');
  const network = picked === OTHER ? null : (networks.find((n) => n.ip === picked) ?? networks[0] ?? null);
  const address = network ? network.ip : typed;
  const recommended = recommendedNetwork(networks);
  const problem = useProblem(rule, address);

  // Networks come and go (a VPN switched on, another Wi-Fi): look again when the code is shown.
  useEffect(() => {
    void useApp.getState().refreshStatus();
  }, []);

  const endpoint = endpointUrl(address.trim(), rule.localPort);
  const link = list ? pairingUrl(address.trim(), rule.localPort, list.token) : '';
  // The token is a secret of sorts: the line under the code stops where it starts.
  const shown = link.replace(/token=.*$/, 'token=…');

  return (
    <>
      {problem ? (
        <div className="flex h-[176px] w-[176px] flex-col items-center justify-center gap-2 self-center rounded-[6px] border border-dashed border-strong bg-raised px-3 text-center text-[12px] text-muted">
          {problem.text}
          {problem.settings && (
            <Button size="xs" variant="ghost" onClick={() => openConnect('settings')}>
              Open Settings
            </Button>
          )}
        </div>
      ) : (
        // Dark on white in both themes, the one literal white in the app: scanners expect a
        // light quiet zone around dark modules, and a code drawn in the dark theme's colours
        // does not scan reliably.
        <div className="self-center rounded-[6px] bg-white p-2">
          <QRCodeSVG value={link} size={160} level="M" marginSize={2} bgColor="#ffffff" fgColor="#000000" title="Pairing code" />
        </div>
      )}
      <div className="flex flex-col gap-1.5">
        <Select aria-label="The network the device is on" value={network ? network.ip : OTHER} onChange={(e) => setPicked(e.target.value)} className="w-full">
          {networks.map((n) => (
            <option key={n.ip} value={n.ip}>
              {networkName(n)} · {n.ip}
              {n === recommended && networks.length > 1 ? ' (recommended)' : ''}
            </option>
          ))}
          <option value={OTHER}>Other address…</option>
        </Select>
        {!network && <TextInput aria-label={`${THIS_MACHINE_TITLE}'s address`} placeholder="192.168.1.10" value={typed} onChange={(e) => setTyped(e.target.value)} className="w-full" />}
        <p className={cx('text-[11px] text-pretty', network?.kind === 'vpn' ? 'text-warn' : 'text-faint')}>{scanHint(network)}</p>
      </div>
      <div className="text-center font-mono text-[11px] text-muted [overflow-wrap:anywhere]" title={problem ? undefined : 'Opening this address on a device pairs that device'}>
        {problem ? endpoint : shown}
      </div>
      <div className="flex gap-2">
        <Button className="flex-1" disabled={Boolean(problem)} title="The address inside the code. Opening it on a device pairs that device." onClick={() => copy(link, 'the pairing address')}>
          Copy address
        </Button>
        <Button
          className="flex-1"
          variant="ghost"
          disabled={!list}
          title="Anyone who scans the code can use the port: make a new one if it got around. Codes shown or photographed before stop working; devices already paired stay paired."
          onClick={() => run(resetToken(), 'Could not make a new code')}
        >
          New code
        </Button>
      </div>

      <div className="flex flex-col gap-2.5">
        {ports.length > 1 && (
          <Field label="Port">
            <Select value={rule.id} onChange={(e) => onPick(e.target.value)} className="w-full">
              {ports.map((port) => (
                <option key={port.id} value={port.id}>
                  :{port.localPort} → {reachLine(port)}
                </option>
              ))}
            </Select>
          </Field>
        )}
        <div className="flex min-w-0 flex-col gap-1.5">
          <span className="text-[11px] text-muted">Endpoint</span>
          <div className="flex min-w-0 items-center gap-1">
            <span className="min-w-0 flex-1 font-mono text-[11px] [overflow-wrap:anywhere]">
              {endpoint}
            </span>
            <IconButton label="Copy the endpoint" onClick={() => copy(endpoint, 'the endpoint')}>
              <Copy size={13} />
            </IconButton>
          </div>
          <span className="text-[11px] text-faint">
            {rule.anyDomain ? (
              'The app puts this in front of each URL it calls.'
            ) : (
              <>
                The app sends its requests here and they go on to <span className="font-mono text-muted">{rule.remoteHost}</span>.
              </>
            )}
          </span>
        </div>
      </div>
    </>
  );
}

interface PairPanelProps {
  editor: RuleEditor<ExposedPort>;
  /** Set when the `pair` command asked for the panel: it scrolls into view and takes the focus, then calls `onFocused`. */
  focus: boolean;
  onFocused: () => void;
}

/**
 * The right rail of Exposed ports: the QR code a device scans to be let into the
 * selected port, when only paired devices may use it, and the devices let in so far.
 * The code holds the address of the port's pair page with the secret token; asking for
 * that page is what pairs a device.
 */
export function PairPanel({ editor, focus, onFocused }: PairPanelProps) {
  const ref = useRef<HTMLElement>(null);
  const proxyPort = useApp((s) => s.settings?.port);
  const saveRules = useApp((s) => s.saveRules);

  useEffect(() => {
    if (!focus) return;
    ref.current?.scrollIntoView({ block: 'nearest' });
    ref.current?.focus({ preventScroll: true });
    onFocused();
  }, [focus, onFocused]);

  const { draft, isNew, rules } = editor;
  // The port as it is saved: that is what listens, and what a code can point at.
  const saved = draft && !isNew ? (rules.find((rule) => rule.id === draft.id) ?? null) : null;
  const paired = rules.filter((rule) => rule.pairedOnly);

  // As the old Pair dialog offered: a port for any host on the usual number, limited to paired devices.
  const makePort = () => {
    const current = useApp.getState().rules;
    if (!current) return;
    const rule: ExposedPort = { ...newExposedPort(), localPort: freePort(current.exposedPorts, proxyPort), anyDomain: true, pairedOnly: true };
    void saveRules({ ...current, exposedPorts: [...current.exposedPorts, rule] }).then(() => {
      if (useApp.getState().rules?.exposedPorts.some((other) => other.id === rule.id)) editor.select(rule.id);
    });
  };

  let body;
  if (saved?.pairedOnly) {
    body = <PairCode key={saved.id} rule={saved} ports={paired} onPick={editor.select} />;
  } else {
    body = (
      <div className="flex flex-col gap-2.5 text-[12px] text-pretty text-muted">
        {isNew && draft?.pairedOnly ? (
          <p>Save this port to show its code.</p>
        ) : (
          <p>This port is open to every device, paired or not. Tick “Only paired devices may use it” to limit it to the devices you pair here.</p>
        )}
        {paired.length > 0 ? (
          <>
            <p>These ports ask for pairing:</p>
            <div className="flex flex-col gap-1.5">
              {paired.map((port) => (
                <Button key={port.id} variant="ghost" onClick={() => editor.select(port.id)} className="justify-start font-mono">
                  :{port.localPort} → {reachLine(port)}
                </Button>
              ))}
            </div>
          </>
        ) : (
          <>
            <p>No port asks for pairing yet.</p>
            <Button onClick={makePort} className="self-start">
              Make a port for any host on {freePort(rules, proxyPort)}
            </Button>
          </>
        )}
      </div>
    );
  }

  return (
    <section ref={ref} tabIndex={-1} aria-label="Pair a device" className="flex flex-col gap-3.5 rounded-lg border border-line bg-panel p-[18px] outline-none focus-visible:border-wire">
      <div className="flex items-center gap-2">
        <Tag>pair</Tag>
        <h3 className="text-[14px] font-semibold">Scan to pair a device</h3>
      </div>
      {body}
      <Paired />
      <p className="text-[12px] text-pretty text-muted">Pairing keeps other people on the network off the port. It is not a login: the code and the traffic cross the network in plain HTTP.</p>
    </section>
  );
}
