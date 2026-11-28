import type { ReactNode } from 'react';
import { useApp } from '../store/app';
import { useUi } from '../store/ui';
import { useUpdate } from '../store/update';
import { cx } from './ui';
import { keys, OS } from '../lib/platform';

/** A key and what it does. It is drawn as a button that does the same, for whoever has a hand on the mouse. */
export interface HintSpec {
  keys: string;
  does: string;
  onClick: () => void;
}

/** Shown only while a newer version is known; opens the update dialog. */
function UpdateNotice() {
  const check = useUpdate((s) => s.check);
  const openDialog = useUi((s) => s.openDialog);
  if (!check?.updateAvailable) return null;
  return (
    <button
      type="button"
      onClick={() => openDialog({ kind: 'update' })}
      title={`Version ${check.latestVersion} is out (you have ${check.currentVersion}). Click for what changed.`}
      className="-my-[3px] flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border border-wire bg-wire-bg py-px pl-1.5 pr-2 font-semibold text-wire hover:bg-wire hover:text-panel"
    >
      <span aria-hidden className="relative flex h-[7px] w-[7px]">
        <span className="update-ping absolute inset-0 rounded-full bg-wire" />
        <span className="relative h-[7px] w-[7px] rounded-full bg-current" />
      </span>
      Update to {check.latestVersion}
    </button>
  );
}

/**
 * The bar under every view: what the view holds on the left (`children`), its keys on
 * the right. `follow` adds the toggle that keeps the newest row selected, for the views
 * that list what arrives.
 */
export function StatusBar({ children, hints, follow = false }: { children: ReactNode; hints: HintSpec[]; follow?: boolean }) {
  const following = useUi((s) => s.follow);
  const setFollow = useUi((s) => s.setFollow);
  const systemProxy = useApp((s) => s.status?.systemProxyEnabled ?? false);

  return (
    <footer className="flex shrink-0 items-center gap-4 border-t border-line bg-panel px-3.5 py-[5px] font-mono text-[11px] text-faint">
      <span className="min-w-0 truncate">{children}</span>
      {follow && (
        <button
          type="button"
          aria-pressed={following}
          title={following ? 'The newest row stays selected as traffic arrives. Click to stop.' : 'Keep the newest row selected as traffic arrives'}
          onClick={() => setFollow(!following)}
          className={cx('shrink-0 hover:text-fg', following && 'font-semibold text-fg')}
        >
          follow
        </button>
      )}
      {systemProxy && (
        <span className="shrink-0 whitespace-nowrap text-signal-fg" title={`${OS} sends its HTTP and HTTPS traffic through this proxy`}>
          system proxy on
        </span>
      )}
      <span className="ml-auto flex shrink-0 items-center gap-3.5">
        {hints.map((hint) => (
          <button key={hint.keys} type="button" onClick={hint.onClick} className="shrink-0 whitespace-nowrap hover:text-fg">
            {keys(hint.keys)} {hint.does}
          </button>
        ))}
      </span>
      <UpdateNotice />
    </footer>
  );
}
