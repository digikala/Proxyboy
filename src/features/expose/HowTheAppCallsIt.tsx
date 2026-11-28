import { Caption } from '../../components/ui';
import { endpointUrl } from '../../lib/pairing';
import { TRACE_PATH } from './exposeParts';
import { THIS_MACHINE } from '../../lib/platform';

/** The artboard's examples: what the app wants, and the part of it that follows the port. */
const CALLS: { wants: string; rest: string }[] = [
  { wants: 'https://api.shop.test/v1/users?page=2', rest: 'https://api.shop.test/v1/users?page=2' },
  { wants: 'the same, in short', rest: 'api.shop.test/v1/users?page=2' },
  { wants: 'http://legacy.shop.test/ping', rest: 'http://legacy.shop.test/ping' },
];

const GRID = 'grid grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)] items-center gap-x-4 px-3.5';

/** For an any-host port: how an app puts the port in front of its URLs, with this Mac's address. */
export function HowTheAppCallsIt({ mac, port }: { mac: string; port: number }) {
  const endpoint = endpointUrl(mac, port || 0);
  return (
    <>
      <section aria-label="How the app calls it" className="flex min-w-0 flex-col gap-2">
        <Caption>How the app calls it</Caption>
        <div className="overflow-x-auto rounded-lg border border-line bg-panel">
          <div role="table" aria-label="How the app calls it" className="min-w-[560px]">
            <div role="row" className={`${GRID} h-[30px] border-b border-line font-mono text-[10px] tracking-[0.08em] text-faint uppercase`}>
              <span role="columnheader">The app wants</span>
              <span role="columnheader">It sends</span>
            </div>
            {CALLS.map((call) => (
              <div key={call.wants} role="row" className={`${GRID} min-h-10 border-b border-raised py-1.5 font-mono text-[12px] last:border-b-0`}>
                <span role="cell" className="text-muted [overflow-wrap:anywhere]">
                  {call.wants}
                </span>
                <span role="cell" className="[overflow-wrap:anywhere]">
                  <span className="font-semibold text-signal-fg">{endpoint}/</span>
                  {call.rest}
                </span>
              </div>
            ))}
          </div>
        </div>
        <p className="text-[12px] text-pretty text-muted">
          One line in the app: put the lime part in front of the original URL. Capture lists each call under its real server, and mocks, redirects and scripts written for the real URL still apply.
        </p>
      </section>
      <ul className="flex list-disc flex-col gap-1.5 pl-4 text-[12px] text-muted">
        <li>Redirects and cookies come back in the port's terms, so the app stays on the port.</li>
        <li>
          Trace lines go to{' '}
          <span className="font-mono [overflow-wrap:anywhere] text-fg">
            {endpoint}
            {TRACE_PATH}
          </span>
        </li>
        <li>The app needs permission for plain HTTP to {THIS_MACHINE}. Exposed ports do not carry WebSockets.</li>
      </ul>
    </>
  );
}
