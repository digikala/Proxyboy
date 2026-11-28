import { useState, type ReactNode } from 'react';
import { matchesUrl } from '../../lib/filters';
import type { MatchMode, Matcher } from '../../lib/types';
import { Caption, Checkbox, Field, Select, TextInput, cx } from '../../components/ui';
import { useMatchCount } from './useRuleStats';

const METHODS = ['ANY', 'GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS'];

const MODES: { id: MatchMode; label: string; hint: string }[] = [
  { id: 'wildcard', label: 'Wildcard', hint: '* is any text, ? is one character.' },
  { id: 'regex', label: 'Regex', hint: 'A regular expression, tested against the whole URL.' },
  { id: 'exact', label: 'Exact URL', hint: 'The URL has to be identical, query included.' },
];

interface MatcherFieldsProps {
  matcher: Matcher;
  onChange: (matcher: Matcher) => void;
  /** The caption over the fields; null for none. */
  caption?: string | null;
  /** More controls on the first row, after Match. */
  extra?: ReactNode;
  /** Under the fields: a line about what this tool does with the match, or a control of its own. */
  hint?: ReactNode;
}

/**
 * Which requests a rule takes: method, URL, how the URL is read, and whether what lies
 * below the path counts too. Under them, how many of the captured flows it takes right
 * now, and a field to try one more URL against it.
 */
export function MatcherFields({ matcher, onChange, caption = 'When a request matches', extra, hint }: MatcherFieldsProps) {
  const [sample, setSample] = useState('');
  const { count, total } = useMatchCount(matcher);
  const mode = MODES.find((m) => m.id === matcher.mode)!;
  const sampleMatches = sample.trim() ? matchesUrl(matcher.url.trim(), matcher.mode, matcher.includeSubpaths, sample.trim()) : null;

  return (
    <fieldset className="flex min-w-0 flex-col gap-2.5">
      {caption !== null && (
        <legend className="pb-2">
          <Caption>{caption}</Caption>
        </legend>
      )}
      <div className="flex flex-wrap items-end gap-2.5">
        <Field label="Method">
          <Select value={matcher.method} onChange={(e) => onChange({ ...matcher, method: e.target.value })}>
            {METHODS.map((m) => (
              <option key={m} value={m}>
                {m === 'ANY' ? 'Any' : m}
              </option>
            ))}
            {!METHODS.includes(matcher.method) && <option value={matcher.method}>{matcher.method}</option>}
          </Select>
        </Field>
        <Field label="URL" className="flex-[1_1_320px]">
          <TextInput placeholder="https://api.example.com/v1/users*" value={matcher.url} onChange={(e) => onChange({ ...matcher, url: e.target.value })} />
        </Field>
        <Field label="Match">
          <Select title={mode.hint} value={matcher.mode} onChange={(e) => onChange({ ...matcher, mode: e.target.value as MatchMode })}>
            {MODES.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </Select>
        </Field>
        {extra}
      </div>
      <div className="flex flex-wrap items-center gap-x-[18px] gap-y-2 text-[12px]">
        {matcher.mode !== 'regex' && (
          <Checkbox checked={matcher.includeSubpaths} onChange={(includeSubpaths) => onChange({ ...matcher, includeSubpaths })} label={<span className="text-muted">Include everything below this path</span>} />
        )}
        <span role="status" className={cx('ml-auto font-mono text-[11px]', count > 0 ? 'text-signal-fg' : 'text-faint')}>
          matches {count} of {total} captured {total === 1 ? 'flow' : 'flows'}
        </span>
      </div>
      {hint && <div className="text-[12px] text-muted">{hint}</div>}
      <div className="flex items-center gap-2">
        <TextInput small aria-label="Test your rule" className="min-w-0 flex-1" placeholder="Test your rule: paste a URL" value={sample} onChange={(e) => setSample(e.target.value)} />
        {sampleMatches !== null && <span className={cx('shrink-0 font-mono text-[11px]', sampleMatches ? 'text-signal-fg' : 'text-err')}>{sampleMatches ? 'matches' : 'no match'}</span>}
      </div>
    </fieldset>
  );
}
