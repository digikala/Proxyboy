import { useState } from 'react';
import { ChevronRight, Plus, X } from 'lucide-react';
import type { ExposedPort, ExposedTarget, Network } from '../../lib/types';
import { Button, Caption, Checkbox, Field, IconButton, Segmented, TextInput, cx } from '../../components/ui';
import { DEFAULT_SELECTOR_HEADER, listenHint, parseHost, portOf, type Reach } from './exposeParts';
import { THIS_MACHINE, THIS_MACHINE_TITLE } from '../../lib/platform';

const REACHES: { id: Reach; label: string }[] = [
  { id: 'one', label: 'One host' },
  { id: 'several', label: 'Several, picked by a header' },
  { id: 'any', label: 'Any host, named in the path' },
];

function PortInput({ value, onChange, label, className }: { value: number; onChange: (port: number) => void; label?: string; className?: string }) {
  return <TextInput aria-label={label} inputMode="numeric" value={value || ''} onChange={(e) => onChange(portOf(e.target.value))} className={className} />;
}

interface ThePortProps {
  rule: ExposedPort;
  reach: Reach;
  onReach: (reach: Reach) => void;
  onChange: (patch: Partial<ExposedPort>) => void;
  /** This Mac's networks, for the hint on where the port listens. */
  networks: Network[] | undefined;
}

/** "THE PORT": the local port, what it reaches, and who may use it. */
export function ThePort({ rule, reach, onReach, onChange, networks }: ThePortProps) {
  // A host pasted as a URL is taken apart when the field is left; ⌘S before that is handled by the save.
  const splitRemote = () => {
    const { host, port } = parseHost(rule.remoteHost, rule.remotePort);
    if (host !== rule.remoteHost || port !== rule.remotePort) onChange({ remoteHost: host, remotePort: port });
  };

  return (
    <fieldset className="flex min-w-0 flex-col gap-3">
      <legend className="pb-2">
        <Caption>The port</Caption>
      </legend>
      <div className="flex flex-col gap-1.5">
        <div className="flex flex-wrap items-end gap-3">
          <Field label="Local port" className="w-[110px] shrink-0">
            <PortInput value={rule.localPort} onChange={(localPort) => onChange({ localPort })} />
          </Field>
          <div className="flex min-w-0 flex-col gap-1.5 text-[11px] text-muted">
            <span aria-hidden="true">Reaches</span>
            <Segmented label="Reaches" options={REACHES} value={reach} onChange={onReach} className="max-w-full" />
          </div>
        </div>
        <p className="text-[11px] text-faint">{listenHint(networks, rule.localPort)}</p>
      </div>

      {reach !== 'any' && (
        <div className="flex flex-col gap-1.5">
          <div className="flex flex-wrap items-end gap-3">
            <Field label={reach === 'several' ? 'Default host' : 'Remote host'} className="min-w-0 flex-[1_1_260px]">
              <TextInput placeholder="stage.example.com" value={rule.remoteHost} onChange={(e) => onChange({ remoteHost: e.target.value })} onBlur={splitRemote} className="w-full" />
            </Field>
            <Field label="Port" className="w-[110px] shrink-0">
              <PortInput value={rule.remotePort} onChange={(remotePort) => onChange({ remotePort })} />
            </Field>
          </div>
          <p className="text-[11px] text-faint">
            {reach === 'several' ? 'Requests without the header go here. ' : ''}TLS is used for the connection to the remote host only when its port is 443, unless Advanced says otherwise.
          </p>
        </div>
      )}

      <div className="flex flex-col gap-1">
        <div title={`${THIS_MACHINE_TITLE} is always allowed.`}>
          <Checkbox
            checked={rule.pairedOnly}
            onChange={(pairedOnly) => onChange({ pairedOnly })}
            label={
              <>
                <span className="text-[13px] text-fg">Only paired devices may use it</span> <span className="ml-1 text-muted">(everyone else gets a 403)</span>
              </>
            }
          />
        </div>
        {!rule.pairedOnly && reach === 'any' && <p className="pl-[22px] text-[12px] text-warn">Anyone on your network can reach any server through this port, including services running on {THIS_MACHINE}.</p>}
      </div>
    </fieldset>
  );
}

const DOMAIN_GRID = 'grid grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)_96px_28px] items-center gap-x-3 px-3.5';

/** "MORE DOMAINS": the header values that pick another server, and the header's name. */
export function MoreDomains({ rule, onChange }: { rule: ExposedPort; onChange: (patch: Partial<ExposedPort>) => void }) {
  const targets = rule.targets ?? [];
  const headerName = (rule.targetHeader ?? '').trim() || DEFAULT_SELECTOR_HEADER;
  const setTarget = (index: number, patch: Partial<ExposedTarget>) => onChange({ targets: targets.map((t, i) => (i === index ? { ...t, ...patch } : t)) });

  return (
    <section aria-label="More domains" className="flex min-w-0 flex-col gap-2">
      <Caption>More domains</Caption>
      <p className="text-[12px] text-pretty text-muted">
        A request carrying <span className="font-mono text-fg">{headerName}: &lt;value&gt;</span> goes to the matching domain below; requests without the header go to the default host.
      </p>
      {targets.length > 0 && (
        <div role="table" aria-label="More domains" className="overflow-hidden rounded-lg border border-line bg-panel">
          <div role="row" className={cx(DOMAIN_GRID, 'h-[30px] border-b border-line font-mono text-[10px] tracking-[0.08em] text-faint uppercase')}>
            <span role="columnheader">Header value</span>
            <span role="columnheader">Host</span>
            <span role="columnheader">Port</span>
            <span role="columnheader" aria-label="Remove" />
          </div>
          {targets.map((target, index) => (
            // Rows have no id of their own; index keys are fine because rows are only appended or removed.
            <div key={index} role="row" className={cx(DOMAIN_GRID, 'h-11 border-b border-raised last:border-b-0')}>
              <span role="cell" className="min-w-0">
                <TextInput aria-label={`Header value of domain ${index + 1}`} placeholder={target.host || 'search'} value={target.name} onChange={(e) => setTarget(index, { name: e.target.value })} className="w-full" />
              </span>
              <span role="cell" className="min-w-0">
                <TextInput
                  aria-label={`Host of domain ${index + 1}`}
                  placeholder="search.example.com"
                  value={target.host}
                  onChange={(e) => setTarget(index, { host: e.target.value })}
                  onBlur={() => {
                    const { host, port } = parseHost(target.host, target.port);
                    if (host !== target.host || port !== target.port) setTarget(index, { host, port });
                  }}
                  className="w-full"
                />
              </span>
              <span role="cell" className="min-w-0">
                <PortInput label={`Port of domain ${index + 1}`} value={target.port} onChange={(port) => setTarget(index, { port })} className="w-full" />
              </span>
              <span role="cell">
                <IconButton label={`Remove domain ${index + 1}`} onClick={() => onChange({ targets: targets.filter((_, i) => i !== index) })}>
                  <X size={14} />
                </IconButton>
              </span>
            </div>
          ))}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-3">
        <Button onClick={() => onChange({ targets: [...targets, { name: '', host: '', port: 443 }] })}>
          <Plus size={13} />
          Add domain
        </Button>
        <label className="flex items-center gap-2 text-[12px] text-muted">
          Header name
          <TextInput placeholder={DEFAULT_SELECTOR_HEADER} value={rule.targetHeader ?? ''} onChange={(e) => onChange({ targetHeader: e.target.value })} className="w-[190px]" />
        </label>
      </div>
    </section>
  );
}

/** "Advanced": Preserve Host and Force TLS, folded away; open from the start when either is on. */
export function Advanced({ rule, onChange }: { rule: ExposedPort; onChange: (patch: Partial<ExposedPort>) => void }) {
  const [open, setOpen] = useState(rule.preserveHost || rule.forceSsl);
  return (
    <section className="flex flex-col gap-2.5">
      <button type="button" aria-expanded={open} aria-controls="expose-advanced" onClick={() => setOpen(!open)} className="flex items-center gap-1.5 self-start text-[12px] text-muted hover:text-fg">
        <ChevronRight size={13} className={cx('transition-transform', open && 'rotate-90')} />
        Advanced
      </button>
      <div id="expose-advanced" hidden={!open} className="flex flex-col gap-2.5 pl-[19px]">
        <div>
          <Checkbox checked={rule.preserveHost} onChange={(preserveHost) => onChange({ preserveHost })} label="Preserve the Host header" />
          <p className="mt-1 pl-[22px] text-[11px] text-faint">The Host header of requests is not changed to the remote host.</p>
        </div>
        <div>
          <Checkbox checked={rule.forceSsl} onChange={(forceSsl) => onChange({ forceSsl })} label="Force TLS to the remote port" />
          <p className="mt-1 pl-[22px] text-[11px] text-faint">Use TLS regardless of the remote port number.</p>
        </div>
      </div>
    </section>
  );
}
