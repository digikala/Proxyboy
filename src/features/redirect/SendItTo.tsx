import type { RedirectRule } from '../../lib/types';
import { Caption, Checkbox, cx } from '../../components/ui';
import { splitHostUrl } from '../drafts';
import { PARTS, arrivesAs, type Part } from './redirectParts';

const GRID = 'grid grid-cols-[88px_minmax(0,1fr)_24px_minmax(0,1fr)] items-center gap-x-3 px-3.5';

/** The value of a part's "leaves as" field, as the field shows it. */
function valueOf(rule: RedirectRule, part: Part): string {
  switch (part) {
    case 'scheme':
      return rule.toScheme;
    case 'host':
      return rule.toHost;
    case 'port':
      return rule.toPort === null ? '' : String(rule.toPort);
    case 'path':
      return rule.toPath;
    case 'query':
      return rule.toQuery;
  }
}

/** The draft with a part's field set to `text`. */
function patchOf(part: Part, text: string): Partial<RedirectRule> {
  switch (part) {
    case 'scheme':
      return { toScheme: text };
    case 'host':
      return { toHost: text };
    case 'port': {
      // Digits only, and never past the last port there is.
      const digits = text.replace(/\D/g, '');
      return { toPort: digits ? Math.min(65535, Number(digits)) : null };
    }
    case 'path':
      return { toPath: text };
    case 'query':
      return { toQuery: text };
  }
}

const LABEL: Record<Part, string> = { scheme: 'Scheme', host: 'Host', port: 'Port', path: 'Path', query: 'Query' };

const TITLE: Partial<Record<Part, string>> = {
  scheme: 'http or https',
  host: 'A host name, or a full URL to split over the empty fields',
  port: "Empty keeps the port, or takes the new scheme's default (80 or 443)",
  path: 'Replaces the path. With a match ending in /*, the rest of the path is kept: /v1/* to /v2/ sends /v1/users to /v2/users',
  query: 'Replaces the whole query',
};

/** "SEND IT TO": each part of the address as the request arrives, and what it leaves as. */
export function SendItTo({ rule, onChange }: { rule: RedirectRule; onChange: (patch: Partial<RedirectRule>) => void }) {
  const from = arrivesAs(rule.matcher);

  return (
    <fieldset className="min-w-0">
      <legend className="pb-2">
        <Caption>Send it to</Caption>
      </legend>
      <div role="table" aria-label="Send it to" className="overflow-hidden rounded-lg border border-line bg-panel">
        <div role="row" className={cx(GRID, 'h-[30px] border-b border-line font-mono text-[10px] tracking-[0.08em] text-faint uppercase')}>
          <span role="columnheader">Part</span>
          <span role="columnheader">Arrives as</span>
          <span role="columnheader" aria-label="becomes" />
          <span role="columnheader">Leaves as (empty keeps it)</span>
        </div>
        {PARTS.map((part) => {
          const value = valueOf(rule, part);
          const set = value.trim() !== '';
          const arrives = from?.[part] ?? null;
          return (
            <div key={part} role="row" className={cx(GRID, 'h-11 border-b border-raised font-mono text-[12px] last:border-b-0')}>
              <span role="rowheader" className="text-muted">
                {part}
              </span>
              <span role="cell" className={cx('truncate', arrives === null && 'text-faint')} title={arrives ?? undefined}>
                {arrives ?? '—'}
              </span>
              <span role="cell" aria-hidden="true" className={set ? 'text-signal-fg' : 'text-faint'}>
                →
              </span>
              <span role="cell" className="min-w-0">
                {/* Its own input, not TextInput: the border changes with the value, and TextInput's own border colour would compete with it. */}
                <input
                  type="text"
                  aria-label={`${LABEL[part]} leaves as`}
                  title={TITLE[part]}
                  placeholder="keep"
                  inputMode={part === 'port' ? 'numeric' : undefined}
                  value={value}
                  onChange={(e) => onChange(patchOf(part, e.target.value))}
                  // A full URL typed or pasted here is split over the fields that are still empty.
                  onBlur={
                    part === 'host'
                      ? () => {
                          const { toScheme, toHost, toPort, toPath, toQuery } = splitHostUrl(rule);
                          if (toHost !== rule.toHost) onChange({ toScheme, toHost, toPort, toPath, toQuery });
                        }
                      : undefined
                  }
                  spellCheck={false}
                  autoComplete="off"
                  autoCorrect="off"
                  autoCapitalize="off"
                  className={cx(
                    'h-[30px] w-full rounded-[5px] border bg-field px-2.5 font-mono text-[12px] placeholder:text-faint focus:border-wire focus:outline-none',
                    set ? 'border-signal text-signal-fg' : 'border-strong text-fg',
                  )}
                />
              </span>
            </div>
          );
        })}
      </div>
      <div className="pt-2.5 pl-1 text-muted">
        <Checkbox checked={rule.preserveHost} onChange={(preserveHost) => onChange({ preserveHost })} label="Keep the original Host header" />
      </div>
    </fieldset>
  );
}
