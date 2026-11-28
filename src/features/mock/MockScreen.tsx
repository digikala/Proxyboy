import { useRef, useState } from 'react';
import { Button, Caption, Field, Segmented, Tag, TextInput } from '../../components/ui';
import { getBackend } from '../../lib/backend';
import { formatClock } from '../../lib/format';
import type { MockRule, MockTarget } from '../../lib/types';
import { extensionFor, newMockRule } from '../drafts';
import { mockTarget } from '../tools';
import { LastFlows } from '../rules/LastFlows';
import { MatcherFields } from '../rules/MatcherFields';
import { RuleScreen } from '../rules/RuleScreen';
import { useRuleEditor, type RuleToolSpec } from '../rules/useRuleEditor';
import { useRuleStats } from '../rules/useRuleStats';
import { MockFileCard } from './MockFileCard';
import { NEW_FILE_TEMPLATE, baseName } from './mockText';

const SPEC: RuleToolSpec<MockRule> = {
  tool: 'mock',
  list: (rules) => rules.mocks,
  withList: (rules, mocks) => ({ ...rules, mocks }),
  enabled: (rules) => rules.mocksEnabled,
  withEnabled: (rules, mocksEnabled) => ({ ...rules, mocksEnabled }),
  create: newMockRule,
};

/** The second line of a mock in the list: `banner.json`, `flags/ (folder)`, `checkout-503.http · 2000 ms`. */
function targetLine(rule: MockRule): string {
  const name = mockTarget(rule);
  const kind = rule.target.kind === 'directory' && rule.target.path ? `${name} (folder)` : name;
  return rule.delayMs > 0 ? `${kind} · ${rule.delayMs} ms` : kind;
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

export function MockScreen() {
  /** The file's text as it is being edited. */
  const [content, setContent] = useState('');
  /** The file's text as it is on disk; null when there is no file yet, or it could not be read. */
  const [disk, setDisk] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  /** The mock answers with an editor-managed file, whose text is edited here. Kept beside the draft, which the options below cannot see. */
  const [managed, setManaged] = useState(false);
  /** Tells a file that is still loading for a rule no longer shown from the one that is. */
  const loading = useRef(0);
  /** What the other kind of target was before A file / A folder was switched, so switching back restores it. */
  const otherTarget = useRef<MockTarget | null>(null);
  /** The text written by the save in progress, which is then what is on disk. */
  const written = useRef<string | null>(null);

  const load = (path: string) => {
    const ticket = ++loading.current;
    void getBackend()
      .then((backend) => backend.readTextFile(path))
      .then(
        (text) => {
          if (ticket !== loading.current) return;
          setContent(text);
          setDisk(text);
        },
        (error) => ticket === loading.current && setLoadError(String(error)),
      );
  };

  const editor = useRuleEditor(SPEC, {
    validate: (rule) => {
      if (!rule.matcher.url.trim()) return 'Enter the URL this mock should match';
      if (rule.target.kind === 'directory' && !rule.target.path.trim()) return 'Choose the folder this mock answers from';
      if (rule.target.kind === 'file' && !rule.target.managed && !rule.target.path) return 'Choose the file this mock answers with';
      return null;
    },
    // Only an editor-managed file is edited here; a folder or a file of your own has nothing unsaved.
    extraDirty: managed && content !== (disk ?? ''),
    prepare: async (rule): Promise<MockRule> => {
      if (rule.target.kind !== 'file' || !rule.target.managed) return rule;
      written.current = content;
      try {
        const path = await (await getBackend()).writeMockFile(rule.id, content, extensionFor(content));
        return { ...rule, target: { kind: 'file', path, managed: true } };
      } catch (error) {
        written.current = null;
        throw new Error(`Could not save the file: ${String(error)}`);
      }
    },
    onSaved: () => {
      if (written.current !== null) setDisk(written.current);
      written.current = null;
    },
    onShow: (rule, request) => {
      loading.current += 1;
      otherTarget.current = null;
      setLoadError(null);
      setDisk(null);
      setManaged(rule !== null && rule.target.kind === 'file' && rule.target.managed);
      if (request?.tool === 'mock') return setContent(request.content);
      if (!rule || rule.target.kind !== 'file') return setContent('');
      if (!rule.target.path) return setContent(NEW_FILE_TEMPLATE);
      setContent('');
      load(rule.target.path);
    },
  });
  /** Every change of target goes through here, so `managed` follows it. */
  const setTarget = (target: MockTarget) => {
    setManaged(target.kind === 'file' && target.managed);
    editor.edit({ target });
  };

  /** A file / A folder. Switching back restores what was there, so a round trip leaves nothing unsaved. */
  const switchKind = (kind: MockTarget['kind']) => {
    if (!editor.draft || editor.draft.target.kind === kind) return;
    const back = otherTarget.current;
    otherTarget.current = editor.draft.target;
    if (kind === 'directory') return setTarget(back?.kind === 'directory' ? back : { kind: 'directory', path: '' });
    // A new file starts from the template, as a new mock does.
    if (!content) setContent(NEW_FILE_TEMPLATE);
    setTarget(back?.kind === 'file' ? back : { kind: 'file', path: '', managed: true });
  };

  const pickFile = async () => {
    const backend = await getBackend();
    const path = await backend.pickFile();
    if (!path) return;
    loading.current += 1;
    setTarget({ kind: 'file', path, managed: false });
    try {
      const text = await backend.readTextFile(path);
      setContent(text);
      setDisk(text);
      setLoadError(null);
    } catch (error) {
      setContent('');
      setDisk(null);
      setLoadError(String(error));
    }
  };

  const pickDirectory = async () => {
    const path = await (await getBackend()).pickDirectory();
    if (path) setTarget({ kind: 'directory', path });
  };

  const stats = useRuleStats();
  const draft = editor.draft;
  const live = editor.toolEnabled ? editor.rules.filter((rule) => rule.enabled) : [];
  const answered = live.reduce((sum, rule) => sum + stats(rule.id).count, 0);
  const status = editor.toolEnabled ? `${plural(live.length, 'mock', 'mocks')} on · ${plural(answered, 'flow', 'flows')} answered locally` : 'mocks are switched off';

  return (
    <RuleScreen
      editor={editor}
      title="Mocks"
      description="Matching requests never reach the server. Proxyboy answers from a file."
      noun="mock"
      command="mock <url> → <file | folder>"
      row={(rule) => ({ match: `${rule.matcher.method} ${rule.matcher.url}`, target: targetLine(rule) })}
      heading={(rule) => (
        <>
          <span className="text-muted">{rule.matcher.method}</span> {rule.matcher.url || 'new mock'}
        </>
      )}
      counted="answered"
      status={status}
      rail={
        draft && (
          <LastFlows
            caption="Last answered"
            flows={stats(draft.id).last}
            middle={(flow) => formatClock(flow.startedAt).slice(0, 8)}
            note={
              <>
                Each one opens in capture, tagged <Tag>mock</Tag>
              </>
            }
          />
        )
      }
    >
      {draft && (
        <>
          <MatcherFields matcher={draft.matcher} onChange={(matcher) => editor.edit({ matcher })} />
          <AnswerWith rule={draft} onKind={switchKind} onFolder={(path) => setTarget({ kind: 'directory', path })} onChoose={() => void (draft.target.kind === 'file' ? pickFile() : pickDirectory())} onDelay={(delayMs) => editor.edit({ delayMs })} />
          {draft.target.kind === 'file' && (
            <MockFileCard
              key={draft.id}
              name={baseName(draft.target.path) || 'new file'}
              content={content}
              onChange={draft.target.managed ? setContent : null}
              saved={!editor.isNew && draft.target.path !== '' && content === disk}
              loadError={loadError}
              onCopyIn={() => setTarget({ kind: 'file', path: '', managed: true })}
              onSave={() => void editor.save()}
            />
          )}
        </>
      )}
    </RuleScreen>
  );
}

interface AnswerWithProps {
  rule: MockRule;
  onKind: (kind: MockTarget['kind']) => void;
  onFolder: (path: string) => void;
  onChoose: () => void;
  onDelay: (delayMs: number) => void;
}

/** What the mock answers with: a file or a folder, where it is, and how long to wait first. */
function AnswerWith({ rule, onKind, onFolder, onChoose, onDelay }: AnswerWithProps) {
  const { target } = rule;
  return (
    <fieldset className="flex min-w-0 flex-col gap-2.5">
      <legend className="pb-2">
        <Caption>Answer with</Caption>
      </legend>
      <div className="flex flex-wrap items-end gap-2.5">
        <Segmented
          label="Answer with"
          value={target.kind}
          onChange={onKind}
          options={[
            { id: 'file', label: 'A file' },
            { id: 'directory', label: 'A folder' },
          ]}
        />
        {target.kind === 'file' ? (
          <Field label="File" className="flex-[1_1_300px]">
            <TextInput readOnly value={target.path} placeholder={target.managed ? 'Kept with Proxyboy\'s mocks once you save' : ''} title={target.path || undefined} />
          </Field>
        ) : (
          <Field label="Folder" className="flex-[1_1_300px]">
            <TextInput placeholder="/path/to/folder" value={target.path} onChange={(e) => onFolder(e.target.value)} title={target.path || undefined} />
          </Field>
        )}
        <Button onClick={onChoose} className="h-[30px]">
          Choose…
        </Button>
        <Field label="Delay, ms" className="flex-[0_0_96px]">
          {/* Digits only: any whole number of milliseconds, from 0. */}
          <TextInput inputMode="numeric" value={String(rule.delayMs)} onChange={(e) => onDelay(Number(e.target.value.replace(/\D/g, '').slice(0, 9)) || 0)} />
        </Field>
      </div>
      {target.kind === 'directory' && (
        <p className="text-[12px] text-muted">
          The rest of the request&apos;s path, after the part the URL matches, picks the file in this folder. A mock for <span className="font-mono text-fg">https://cdn.example.com/assets/*</span> answers{' '}
          <span className="font-mono text-fg">/assets/js/app.js</span> with <span className="font-mono text-fg">js/app.js</span>.
        </p>
      )}
    </fieldset>
  );
}
