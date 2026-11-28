import { openTool } from '../features/openTool';
import { liveRules } from '../features/tools';
import { useApp } from '../store/app';
import { useUi } from '../store/ui';
import { Caption, LiveChip } from './ui';

/** What Proxyboy is doing to the traffic right now: one chip per tool that has rules switched on. */
export function LiveRules() {
  const rules = useApp((s) => s.rules);
  const status = useApp((s) => s.status);
  const skipped = useApp((s) => s.settings?.sslExclude.length ?? 0);
  const openConnect = useUi((s) => s.openConnect);

  const live = liveRules(rules, status);
  const open = live.ports.filter((port) => !port.error && !port.warning);
  const troubled = live.ports.filter((port) => port.error || port.warning);
  const nothing = live.mock + live.redirect + live.script + live.ports.length === 0;

  return (
    <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-line px-3.5 py-1.5 font-mono text-[11px]">
      <Caption>LIVE RULES</Caption>
      {live.mock > 0 && (
        <LiveChip verb="mock" onClick={() => openTool('mock')}>
          {live.mock} on
        </LiveChip>
      )}
      {live.redirect > 0 && (
        <LiveChip verb="redirect" onClick={() => openTool('redirect')}>
          {live.redirect} on
        </LiveChip>
      )}
      {live.script > 0 && (
        <LiveChip verb="script" onClick={() => openTool('script')}>
          {live.script} on
        </LiveChip>
      )}
      {open.length > 0 && (
        <LiveChip verb="expose" onClick={() => openTool('expose')}>
          {open.map((port) => `:${port.port}`).join(' ')}
        </LiveChip>
      )}
      {troubled.map((port) => (
        <LiveChip key={port.ruleId} verb="expose" tone={port.error ? 'err' : 'warn'} title={port.error ?? port.warning ?? undefined} onClick={() => openTool('expose', port.ruleId)}>
          :{port.port}
        </LiveChip>
      ))}
      {nothing && <span className="text-faint">no rules on</span>}
      <button type="button" title="Hosts that are left encrypted" onClick={() => openConnect('skip')} className="ml-auto text-faint hover:text-fg">
        HTTPS decrypted · {skipped === 0 ? 'no hosts' : skipped === 1 ? '1 host' : `${skipped} hosts`} skipped
      </button>
    </div>
  );
}
