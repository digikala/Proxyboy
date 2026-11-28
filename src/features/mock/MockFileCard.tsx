import { CodeView } from '../../components/CodeView';
import { Button, Card, Segmented } from '../../components/ui';
import { detectFormat, formatJsonBody } from '../../lib/httpMessageLanguage';
import { useUi } from '../../store/ui';
import { extensionFor } from '../drafts';
import { jsonCheck, withHead, withoutHead } from './mockText';
import { keys } from '../../lib/platform';

interface MockFileCardProps {
  /** What the card is headed with: the file's name. */
  name: string;
  content: string;
  /** Null for a file chosen with Choose…: it is shown, not edited. */
  onChange: ((content: string) => void) | null;
  /** The text is as it is on disk. */
  saved: boolean;
  /** Why the file could not be read, if it could not. */
  loadError: string | null;
  /** Makes a chosen file an editor-managed copy. */
  onCopyIn: () => void;
  onSave: () => void;
}

/** A mock's file: what it holds, in the code editor, with how the engine will read it. */
export function MockFileCard({ name, content, onChange, saved, loadError, onCopyIn, onSave }: MockFileCardProps) {
  const showToast = useUi((s) => s.showToast);
  const editable = onChange !== null;
  // How the engine reads the text: a full message only when it starts with "HTTP/".
  const format = detectFormat(content);
  const holds = format.kind === 'body' ? 'body' : 'message';
  const language = format.kind !== 'body' ? 'http' : extensionFor(content) === 'json' ? 'json' : 'text';
  const json = jsonCheck(content);

  const format_ = () => {
    const formatted = formatJsonBody(content);
    if (formatted === null) showToast('The body is not valid JSON, so it was left as it is');
    else if (formatted !== content) onChange?.(formatted);
  };

  return (
    <Card className="flex flex-col overflow-hidden">
      <div className="flex flex-wrap items-center gap-3 border-b border-line px-3 py-2 text-[12px]">
        <span className="min-w-0 truncate font-mono" title={name}>
          {name}
        </span>
        <Segmented
          small
          label="File holds"
          className="ml-auto"
          value={holds}
          onChange={(next) => {
            if (!onChange || next === holds) return;
            onChange(next === 'message' ? withHead(content) : withoutHead(content));
          }}
          options={[
            { id: 'body', label: 'Body only', disabled: !editable },
            { id: 'message', label: 'Status, headers and body', disabled: !editable },
          ]}
        />
      </div>
      {!editable && (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-3 py-2 text-[12px] text-muted">
          <span className="min-w-0 flex-[1_1_240px]">A file of your own: edit it in your own editor. Changes apply to the next request.</span>
          <Button size="sm" variant="ghost" onClick={onCopyIn}>
            Copy into the built-in editor
          </Button>
        </div>
      )}
      {loadError && <div className="border-b border-line px-3 py-2 font-mono text-[11px] text-err">Could not read the file: {loadError}</div>}
      <div
        className="h-[max(220px,calc(100vh-560px))] py-1"
        // ⌘S here is the editor's own (onSaveRequest); keep it from the screen's, which would save a second time.
        onKeyDown={(e) => {
          if ((e.metaKey || e.ctrlKey) && e.key === 's') e.stopPropagation();
        }}
      >
        <CodeView value={content} language={language} onChange={onChange ?? undefined} onSaveRequest={editable ? onSave : undefined} />
      </div>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t border-line px-3 py-[7px] font-mono text-[11px] text-faint">
        <span>{!editable ? 'read-only' : saved ? 'saved' : 'unsaved'}</span>
        {format.kind === 'invalid' && <span className="text-warn">the first line is not a status line such as HTTP/1.1 200 OK, so all of it is sent as the body</span>}
        {json?.ok === true && <span>valid JSON body</span>}
        {json?.ok === false && (
          <span className="min-w-0 truncate text-warn" title={json.error}>
            {json.error}
          </span>
        )}
        {editable && (
          <button type="button" onClick={format_} title="Pretty-print the JSON body" className="text-muted hover:text-fg hover:underline">
            Format
          </button>
        )}
        <span className="ml-auto">{keys(editable ? '⌘S save · ⌘F find' : '⌘F find')}</span>
      </div>
    </Card>
  );
}
