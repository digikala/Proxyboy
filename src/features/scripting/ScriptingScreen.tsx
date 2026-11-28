import type { ReactNode } from 'react';
import type { ScriptRule } from '../../lib/types';
import { CodeView } from '../../components/CodeView';
import { Card, Checkbox } from '../../components/ui';
import { newScriptRule } from '../drafts';
import { MatcherFields } from '../rules/MatcherFields';
import { RuleScreen } from '../rules/RuleScreen';
import { useRuleEditor, type RuleToolSpec } from '../rules/useRuleEditor';
import { useRuleStats } from '../rules/useRuleStats';
import { hasName } from '../tools';
import { ScriptConsole } from './ScriptConsole';
import { ScriptReference } from './ScriptReference';

const SPEC: RuleToolSpec<ScriptRule> = {
  tool: 'script',
  list: (rules) => rules.scripts,
  withList: (rules, scripts) => ({ ...rules, scripts }),
  enabled: (rules) => rules.scriptsEnabled,
  withEnabled: (rules, scriptsEnabled) => ({ ...rules, scriptsEnabled }),
  create: newScriptRule,
};

function validate(rule: ScriptRule): string | null {
  if (!rule.matcher.url.trim()) return 'Enter the URL this script should match';
  if (!rule.runOnRequest && !rule.runOnResponse && !rule.answerWithoutServer) return 'Tick Request, Response or Answer without the server';
  return null;
}

/** Without the server there is nothing to answer but the script, so its response function always runs. */
const runsOnResponse = (rule: ScriptRule) => rule.runOnResponse || rule.answerWithoutServer;

/** When the rule runs, as the list says it: "response", "request and response", "no server". */
function when(rule: ScriptRule): string {
  if (rule.answerWithoutServer) return rule.runOnRequest ? 'request · no server' : 'no server';
  if (rule.runOnRequest && rule.runOnResponse) return 'request and response';
  if (rule.runOnRequest) return 'request';
  if (rule.runOnResponse) return 'response';
  return 'nothing ticked';
}

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** A tick on the matcher's row, centred on its 30px fields. */
function Tick({ checked, onChange, disabled, children }: { checked: boolean; onChange: (checked: boolean) => void; disabled?: boolean; children: ReactNode }) {
  return (
    <div className="flex h-[30px] items-center">
      <Checkbox checked={checked} disabled={disabled} onChange={onChange} label={<span className="text-muted">{children}</span>} />
    </div>
  );
}

export function ScriptingScreen() {
  const editor = useRuleEditor(SPEC, { validate });
  const stats = useRuleStats();
  const draft = editor.draft;

  const on = editor.toolEnabled ? editor.rules.filter((rule) => rule.enabled) : [];
  const changed = on.reduce((sum, rule) => sum + stats(rule.id).count, 0);
  const functions = draft ? [draft.runOnRequest && 'onRequest', runsOnResponse(draft) && 'onResponse'].filter(Boolean).join(' · ') : '';

  return (
    <RuleScreen
      editor={editor}
      title="Scripting"
      description="JavaScript that changes a request on the way out, or the response on the way back."
      noun="script"
      command="script <url>"
      row={(rule) => ({ match: rule.matcher.url, target: hasName(rule.name) ? `${rule.name.trim()} · ${when(rule)}` : when(rule) })}
      heading={(rule) => rule.matcher.url || 'new script'}
      counted="runs"
      status={`${plural(on.length, 'script', 'scripts')} on · ${plural(changed, 'flow', 'flows')} changed`}
      rail={<ScriptReference />}
    >
      {draft && (
        <>
          <MatcherFields
            matcher={draft.matcher}
            onChange={(matcher) => editor.edit({ matcher })}
            caption={null}
            extra={
              <>
                <Tick checked={draft.runOnRequest} onChange={(runOnRequest) => editor.edit({ runOnRequest })}>
                  Request
                </Tick>
                <Tick checked={runsOnResponse(draft)} disabled={draft.answerWithoutServer} onChange={(runOnResponse) => editor.edit({ runOnResponse })}>
                  Response
                </Tick>
              </>
            }
            hint={
              <span className="flex flex-wrap items-center gap-x-3 gap-y-1">
                <Checkbox checked={draft.answerWithoutServer} onChange={(answerWithoutServer) => editor.edit({ answerWithoutServer })} label={<span className="text-muted">Answer without the server</span>} />
                {draft.answerWithoutServer && <span className="text-[11px] text-faint">The server is not asked; onResponse starts from an empty 200.</span>}
              </span>
            }
          />

          <Card className="overflow-hidden">
            <div className="flex items-center gap-3 border-b border-line px-3 py-2 font-mono text-[12px]">
              <span className="min-w-0 truncate">{hasName(draft.name) ? draft.name.trim() : 'script'}.js</span>
              <span className="text-[11px] text-faint">{functions || 'runs no function'}</span>
              <span className="ml-auto text-[11px] text-faint">{editor.dirty ? 'unsaved' : 'saved'}</span>
            </div>
            {/* A taller line than CodeMirror's own, as drawn; the gutter follows the same height. */}
            <div className="h-[356px] [&_.cm-scroller]:font-mono [&_.cm-scroller]:text-[12px] [&_.cm-scroller]:leading-[21px]">
              <CodeView key={draft.id} value={draft.code} language="javascript" wrap={false} onChange={(code) => editor.edit({ code })} onSaveRequest={() => void editor.save()} />
            </div>
          </Card>

          <ScriptConsole key={draft.id} ruleId={draft.id} />
        </>
      )}
    </RuleScreen>
  );
}
