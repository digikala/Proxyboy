import type { RedirectRule } from '../../lib/types';
import { Tag } from '../../components/ui';
import { newRedirectRule } from '../drafts';
import { redirectTarget } from '../tools';
import { LastFlows } from '../rules/LastFlows';
import { MatcherFields } from '../rules/MatcherFields';
import { RuleScreen } from '../rules/RuleScreen';
import { useRuleEditor, type RuleToolSpec } from '../rules/useRuleEditor';
import { useRuleStats } from '../rules/useRuleStats';
import { normalizeRedirect, redirectProblem } from './redirectParts';
import { SendItTo } from './SendItTo';
import { TryIt } from './TryIt';

const SPEC: RuleToolSpec<RedirectRule> = {
  tool: 'redirect',
  list: (rules) => rules.redirects,
  withList: (rules, redirects) => ({ ...rules, redirects }),
  enabled: (rules) => rules.redirectsEnabled,
  withEnabled: (rules, redirectsEnabled) => ({ ...rules, redirectsEnabled }),
  create: newRedirectRule,
};

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Redirects: matching requests go to another scheme, host, port, path or query. */
export function RedirectScreen() {
  const editor = useRuleEditor(SPEC, {
    validate: redirectProblem,
    // The host field is split on blur, but ⌘S may come while it still has the focus.
    prepare: async (draft) => normalizeRedirect(draft),
  });
  const stats = useRuleStats();
  const draft = editor.draft;

  const live = editor.toolEnabled ? editor.rules.filter((rule) => rule.enabled) : [];
  const sent = live.reduce((sum, rule) => sum + stats(rule.id).count, 0);

  return (
    <RuleScreen
      editor={editor}
      title="Redirects"
      description="Matching requests go to a different server. The app never knows."
      noun="redirect"
      command="redirect <url> → <host>"
      row={(rule) => ({ match: rule.matcher.url, target: redirectTarget(rule) })}
      heading={(rule) => (
        <>
          {rule.matcher.url || 'new redirect'} <span className="text-faint">→</span> {redirectTarget(normalizeRedirect(rule))}
        </>
      )}
      counted="sent"
      status={`${plural(live.length, 'redirect', 'redirects')} on · ${plural(sent, 'flow', 'flows')} sent elsewhere`}
      rail={
        draft && (
          <LastFlows
            caption="Last sent elsewhere"
            flows={editor.isNew ? [] : stats(draft.id).last}
            middle={(flow) => flow.path}
            note={
              <>
                Capture lists them under the address the app asked for, tagged <Tag>redirect</Tag>
              </>
            }
          />
        )
      }
    >
      {draft && (
        <>
          <MatcherFields matcher={draft.matcher} onChange={(matcher) => editor.edit({ matcher })} hint="Ending in /* moves everything below that path and keeps the rest of it." />
          <SendItTo rule={draft} onChange={editor.edit} />
          <TryIt rule={draft} />
        </>
      )}
    </RuleScreen>
  );
}
