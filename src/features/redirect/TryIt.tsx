import { useEffect, useMemo, useRef, useState } from 'react';
import { getBackend } from '../../lib/backend';
import type { RedirectRule } from '../../lib/types';
import { Caption, cx } from '../../components/ui';
import { useMatchCount } from '../rules/useRuleStats';
import { diffUrl, normalizeRedirect } from './redirectParts';

/** How many of the matching flows the picker offers: the newest. */
const OFFERED = 200;
/** How long the fields must rest before the engine is asked again. */
const DEBOUNCE_MS = 200;

/** The engine's answer, and the address it answers for. */
type Preview = ({ sent: string } | { error: string }) & { url: string };

/**
 * "TRY IT ON A CAPTURED FLOW": one of the flows the rule takes, and the address the
 * engine would send it to. The engine works it out with the code its pipeline uses, so
 * nothing here guesses at it.
 */
export function TryIt({ rule }: { rule: RedirectRule }) {
  const matching = useMatchCount(rule.matcher).flows;
  const offered = useMemo(() => matching.slice(-OFFERED).reverse(), [matching]);
  const [chosenId, setChosenId] = useState<number | null>(null);
  // The one chosen while it still matches, otherwise the newest.
  const flow = offered.find((f) => f.id === chosenId) ?? offered[0] ?? null;

  const [preview, setPreview] = useState<Preview | null>(null);
  const asked = useRef(0);
  // As the draft would be saved: what the preview shows is what Save would give.
  const ruleJson = JSON.stringify(normalizeRedirect(rule));
  const url = flow?.url ?? null;
  // An answer for another flow is not shown against this one.
  const shown = preview && preview.url === url ? preview : null;

  useEffect(() => {
    const ask = ++asked.current;
    if (url === null) {
      setPreview(null);
      return;
    }
    const timer = setTimeout(() => {
      void getBackend()
        .then((backend) => backend.previewRedirect(JSON.parse(ruleJson) as RedirectRule, url))
        .then(
          (sent) => {
            // An answer to an older question is dropped: the fields have moved on since.
            if (ask === asked.current) setPreview({ sent, url });
          },
          (error: unknown) => {
            if (ask === asked.current) setPreview({ error: error instanceof Error ? error.message : String(error), url });
          },
        );
    }, DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [ruleJson, url]);

  return (
    <section aria-label="Try it" className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2.5">
        <Caption>Try it on a captured flow</Caption>
        {flow && (
          <select
            aria-label="Captured flow"
            value={flow.id}
            onChange={(e) => setChosenId(Number(e.target.value))}
            className="ml-auto h-[26px] max-w-[min(100%,420px)] min-w-0 rounded-[5px] border border-strong bg-field px-2 font-mono text-[12px] text-fg focus:border-wire focus:outline-none"
          >
            {offered.map((f) => (
              <option key={f.id} value={f.id}>
                #{f.id} {f.method} {f.path}
              </option>
            ))}
          </select>
        )}
      </div>
      {flow ? (
        <div className="grid grid-cols-[64px_minmax(0,1fr)] gap-x-3 gap-y-2.5 rounded-lg border border-line bg-panel p-3.5 font-mono text-[13px]">
          <span className="text-faint">asked</span>
          <span className="text-muted [overflow-wrap:anywhere]">{flow.url}</span>
          <span className="text-faint">sent</span>
          <span role="status" className="[overflow-wrap:anywhere]">
            {shown === null ? (
              <span className="text-faint">…</span>
            ) : 'error' in shown ? (
              <span className="text-err">{shown.error}</span>
            ) : (
              diffUrl(flow.url, shown.sent).map((segment, i) => (
                <span key={i} className={cx(segment.changed && 'font-semibold text-signal-fg')}>
                  {segment.text}
                </span>
              ))
            )}
          </span>
        </div>
      ) : (
        <p className="text-[12px] text-muted">None of the captured flows matches this redirect yet.</p>
      )}
    </section>
  );
}
