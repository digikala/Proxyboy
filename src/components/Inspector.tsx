import { useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react';
import { ChevronDown, ChevronUp, X } from 'lucide-react';
import { diffWith, redirectFromFlow, scriptFromFlow, mockFromFlow } from '../features/flowActions';
import { openTool } from '../features/openTool';
import { appliedRules, ruleTitle, type AppliedRule, type RuleTool } from '../features/tools';
import { getBackend } from '../lib/backend';
import { formatBytes, formatClock, formatDuration, headerValue, languageFor, parseCookies, parseForm, parseQuery, prettyBody, rawRequest, rawResponse } from '../lib/format';
import type { BodyData, FlowDetail, Header, SearchScope } from '../lib/types';
import { useApp } from '../store/app';
import { useDevices } from '../store/devices';
import { useFlows } from '../store/flows';
import { activeTextFilter, useUi } from '../store/ui';
import { CodeView, MAX_FIND_MATCHES } from './CodeView';
import { JsonTree } from './JsonTree';
import { KeyValueTable } from './KeyValueTable';
import { Splitter } from './Splitter';
import { Button, EmptyState, IconButton, Kbd, Tabs, Tag, cx, statusColor } from './ui';

/** Loads the full flow and reloads when its summary changes (e.g. the response arrives). */
function useFlowDetail(id: number | null): FlowDetail | null {
  const [detail, setDetail] = useState<FlowDetail | null>(null);
  const stamp = useFlows((s) => {
    const flow = id === null ? undefined : s.byId.get(id);
    return flow ? `${flow.state}:${flow.status}:${flow.responseSize}` : 'gone';
  });

  useEffect(() => {
    if (id === null || stamp === 'gone') {
      setDetail(null);
      return;
    }
    let cancelled = false;
    void getBackend()
      .then((b) => b.getFlow(id))
      .then((d) => {
        if (!cancelled) setDetail(d);
      });
    return () => {
      cancelled = true;
    };
  }, [id, stamp]);

  // While the next flow loads, the previous one stays visible to avoid a flash of the empty state.
  return id === null ? null : detail;
}

// ---------------------------------------------------------------- find in a pane

/** State of one pane's find box, plus ready-made props for the views that can be searched. */
interface PaneFind {
  open: boolean;
  query: string;
  /** Match the user is on; counts freely up and down, views wrap it. */
  index: number;
  /** Matches in the view currently shown. */
  count: number;
  inputRef: React.RefObject<HTMLInputElement | null>;
  setQuery(query: string): void;
  step(delta: 1 | -1): void;
  focus(): void;
  close(): void;
  code: { find: { query: string; index: number }; onFindCount: (count: number) => void; onFindRequest: () => void };
  table: { find: string; onFindCount: (count: number) => void };
}

/**
 * @param flowId    the find position restarts when another flow is shown
 * @param seedFrom  full-text filter scopes whose text is copied into this pane's find box,
 *                  so a flow found by a body search opens with the hit highlighted
 */
function usePaneFind(flowId: number, seedFrom: SearchScope[]): PaneFind {
  const [open, setOpen] = useState(false);
  const [query, setQueryState] = useState('');
  const [index, setIndex] = useState(0);
  const [count, setCount] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const seed = useUi((s) => {
    const text = activeTextFilter(s);
    return text.enabled && (seedFrom as string[]).includes(text.field) ? text.text.trim() : '';
  });
  useEffect(() => {
    if (!seed) return;
    setQueryState(seed);
    setIndex(0);
    setOpen(true);
  }, [seed]);

  useEffect(() => setIndex(0), [flowId]);

  const setQuery = useCallback((next: string) => {
    setQueryState(next);
    setIndex(0);
  }, []);
  const focus = useCallback(() => {
    setOpen(true);
    // The input exists only once the box is open.
    setTimeout(() => {
      inputRef.current?.focus();
      inputRef.current?.select();
    }, 0);
  }, []);
  const close = useCallback(() => {
    setOpen(false);
    setQueryState('');
    setIndex(0);
  }, []);
  const step = useCallback((delta: 1 | -1) => setIndex((i) => i + delta), []);

  return useMemo(
    () => ({
      open,
      query,
      index,
      count,
      inputRef,
      setQuery,
      step,
      focus,
      close,
      code: { find: { query, index }, onFindCount: setCount, onFindRequest: focus },
      table: { find: query, onFindCount: setCount },
    }),
    [open, query, index, count, setQuery, step, focus, close],
  );
}

type FindMode =
  /** Matches can be stepped through (text views). */
  | 'step'
  /** Matching rows are shown, there is nothing to step to (tables). */
  | 'filter'
  /** The current view has no text to search (images, the tree, an empty body). */
  | 'none';

/** Closed, a line that says what it would search; open, the box with its count and steps. */
function FindBox({ find, mode, what }: { find: PaneFind; mode: FindMode; what: string }) {
  if (!find.open) {
    return (
      <button type="button" onClick={find.focus} className="flex shrink-0 items-center gap-1.5 font-mono text-[11px] text-faint hover:text-fg">
        find in {what} <Kbd>⌘F</Kbd>
      </button>
    );
  }

  let status = '';
  if (mode === 'none') status = 'not searchable';
  else if (find.query) {
    const total = find.count >= MAX_FIND_MATCHES ? `${MAX_FIND_MATCHES}+` : String(find.count);
    const current = find.count ? (((find.index % find.count) + find.count) % find.count) + 1 : 0;
    status = mode === 'step' ? `${current}/${total}` : total;
  }
  const canStep = mode === 'step' && find.count > 0;

  return (
    <div className="flex h-6 shrink-0 items-center gap-1 rounded-[5px] border border-strong bg-field pr-0.5 pl-2 focus-within:border-wire">
      <input
        ref={find.inputRef}
        value={find.query}
        onChange={(e) => find.setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            if (canStep) find.step(e.shiftKey ? -1 : 1);
          } else if (e.key === 'Escape') {
            e.stopPropagation();
            find.close();
          }
        }}
        placeholder={`find in ${what}`}
        aria-label={`Find in ${what}`}
        spellCheck={false}
        autoComplete="off"
        className="w-[110px] min-w-0 bg-transparent font-mono text-[11px] text-fg placeholder:text-faint focus:outline-none"
      />
      <span role="status" className={cx('shrink-0 font-mono text-[10px] tabular-nums', find.query && find.count === 0 && mode !== 'none' ? 'text-err' : 'text-faint')}>
        {status}
      </span>
      <IconButton label="Previous match (⇧↩)" disabled={!canStep} onClick={() => find.step(-1)} className="h-5 w-5">
        <ChevronUp size={13} />
      </IconButton>
      <IconButton label="Next match (↩)" disabled={!canStep} onClick={() => find.step(1)} className="h-5 w-5">
        <ChevronDown size={13} />
      </IconButton>
      <IconButton label="Close find (Esc)" onClick={find.close} className="h-5 w-5">
        <X size={12} />
      </IconButton>
    </div>
  );
}

/** How a body will be shown, which decides whether and how it can be searched. */
function bodyFindMode(body: BodyData | null): FindMode {
  return body && body.size > 0 && body.text !== null ? 'step' : 'none';
}

function BodyView({ body, contentType, emptyText, find }: { body: BodyData | null; contentType: string | null; emptyText: string; find: PaneFind }) {
  const language = languageFor(contentType, body?.text ?? null);
  const pretty = useMemo(() => (body?.text ? prettyBody(body.text, language) : ''), [body, language]);

  if (!body || body.size === 0) return <EmptyState>{emptyText}</EmptyState>;

  const type = (contentType ?? '').split(';')[0].trim().toLowerCase();
  if (body.base64 !== null && type.startsWith('image/')) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-2 overflow-auto p-4">
        {/* The checkerboard shows through a transparent image. */}
        <img
          src={`data:${type};base64,${body.base64}`}
          alt="The body, as an image"
          className="max-h-full max-w-full rounded-[5px] border border-line bg-[repeating-conic-gradient(var(--color-raised)_0_25%,var(--color-raised-active)_0_50%)] bg-[length:16px_16px] object-contain"
        />
        <div className="font-mono text-[11px] text-faint">
          {type} · {formatBytes(body.size)}
        </div>
      </div>
    );
  }
  if (body.text === null) {
    return (
      <EmptyState>
        Binary data · {type || 'unknown type'} · {formatBytes(body.size)}
      </EmptyState>
    );
  }
  return (
    <div className="flex h-full min-h-0 flex-col">
      {body.truncated && <div className="shrink-0 px-4 py-1 text-[12px] text-warn">The body was larger than the capture limit and is cut here.</div>}
      <div className="min-h-0 flex-1">
        <CodeView value={pretty} language={language} {...find.code} />
      </div>
    </div>
  );
}

function authRows(headers: Header[]): Header[] {
  const value = headerValue(headers, 'authorization');
  if (!value) return [];
  const [scheme, ...rest] = value.split(' ');
  const token = rest.join(' ');
  const rows: Header[] = [
    { name: 'Scheme', value: scheme },
    { name: 'Credentials', value: token },
  ];
  try {
    if (scheme.toLowerCase() === 'basic') {
      const [user, ...pass] = atob(token).split(':');
      rows.push({ name: 'Username', value: user }, { name: 'Password', value: pass.join(':') });
    } else if (token.split('.').length === 3) {
      // Looks like a JWT: show its claims.
      const payload = token.split('.')[1].replace(/-/g, '+').replace(/_/g, '/');
      rows.push({ name: 'JWT payload', value: JSON.stringify(JSON.parse(atob(payload)), null, 2) });
    }
  } catch {
    // Not decodable; the raw credentials row is still shown.
  }
  return rows;
}

function summaryRows(flow: FlowDetail, applied: AppliedRule[]): Header[] {
  const rows: Header[] = [
    { name: 'URL', value: flow.url },
    // A flow that came in through an exposed port is listed under the remote URL; this is what the client called.
    ...(flow.requestedUrl ? [{ name: 'Requested as', value: flow.requestedUrl }] : []),
    { name: 'Method', value: flow.method },
    { name: 'Status', value: flow.state === 'failed' ? 'Failed' : flow.status === null ? 'Pending' : `${flow.status} ${flow.statusText ?? ''}`.trim() },
    { name: 'Protocol', value: flow.httpVersion },
    { name: 'Client', value: `${flow.client} (${flow.clientAddr})` },
    { name: 'Came in through', value: flow.source === 'exposed' ? 'An exposed port' : 'The proxy' },
    { name: 'Started', value: `${new Date(flow.startedAt).toLocaleDateString()} ${formatClock(flow.startedAt)}` },
    { name: 'Duration', value: formatDuration(flow.durationMs) || '—' },
    { name: 'Request size', value: formatBytes(flow.requestSize) },
    { name: 'Response size', value: formatBytes(flow.responseSize) || '—' },
  ];
  if (flow.upstreamUrl) rows.push({ name: 'Sent to', value: flow.upstreamUrl });
  if (applied.length) rows.push({ name: 'Rules', value: applied.map((rule) => (rule.found ? `${rule.tool} ${ruleTitle(rule.found)}` : rule.tool)).join('\n') });
  if (flow.error) rows.push({ name: 'Error', value: flow.error });
  return rows;
}

// ---------------------------------------------------------------- tabs

type TopTab = 'summary' | 'request' | 'response' | 'cookies' | 'auth';
type RequestPart = 'headers' | 'query' | 'body' | 'raw';
type ResponsePart = 'headers' | 'body' | 'tree' | 'raw';
type CookiePart = 'sent' | 'set';

/** Which part of each tab is shown. Kept above the panes, so it stays as one flow follows another. */
interface Parts {
  request: RequestPart;
  response: ResponsePart;
  cookies: CookiePart;
}

const TOP_TABS: { id: TopTab; label: string }[] = [
  { id: 'summary', label: 'Summary' },
  { id: 'request', label: 'Request' },
  { id: 'response', label: 'Response' },
  { id: 'cookies', label: 'Cookies' },
  { id: 'auth', label: 'Auth' },
];

/** `body · json` once the body is known to hold something. */
function bodyLabel(body: BodyData | null, contentType: string | null): string {
  if (!body || body.size === 0) return 'body';
  if (body.text === null) return 'body · binary';
  return `body · ${languageFor(contentType, body.text)}`;
}

interface Shown {
  parts?: { id: string; label: string }[];
  part?: string;
  onPart?: (id: string) => void;
  content: ReactNode;
  findMode: FindMode;
  /** What the find box searches, for its label. */
  what: string;
}

function show(tab: TopTab, flow: FlowDetail, applied: AppliedRule[], parts: Parts, setParts: (patch: Partial<Parts>) => void, find: PaneFind): Shown {
  switch (tab) {
    case 'summary':
      return { content: <KeyValueTable rows={summaryRows(flow, applied)} {...find.table} />, findMode: 'filter', what: 'summary' };
    case 'auth':
      return { content: <KeyValueTable rows={authRows(flow.requestHeaders)} empty="No Authorization header" {...find.table} />, findMode: 'filter', what: 'auth' };
    case 'cookies': {
      const sent = parseCookies(flow.requestHeaders, 'request');
      const set = parseCookies(flow.responseHeaders, 'response');
      return {
        parts: [
          { id: 'sent', label: `sent ${sent.length}` },
          { id: 'set', label: `set ${set.length}` },
        ],
        part: parts.cookies,
        onPart: (id) => setParts({ cookies: id as CookiePart }),
        content: parts.cookies === 'sent' ? <KeyValueTable rows={sent} empty="No cookies sent" {...find.table} /> : <KeyValueTable rows={set} empty="The answer set no cookies" {...find.table} />,
        findMode: 'filter',
        what: 'cookies',
      };
    }
    case 'request': {
      const contentType = flow.requestContentType;
      const query = parseQuery(flow.url);
      const formBody = (contentType ?? '').includes('x-www-form-urlencoded') && flow.requestBody?.text ? flow.requestBody.text : null;
      const part = parts.request;
      let content: ReactNode;
      let findMode: FindMode = 'filter';
      if (part === 'headers') content = <KeyValueTable rows={flow.requestHeaders} empty="No request headers" {...find.table} />;
      else if (part === 'query') content = <KeyValueTable rows={query} empty="No query parameters" {...find.table} />;
      else if (part === 'raw') {
        findMode = 'step';
        content = <CodeView value={rawRequest(flow)} language="http" {...find.code} />;
      } else if (formBody !== null) content = <KeyValueTable rows={parseForm(formBody)} empty="Empty form" {...find.table} />;
      else {
        findMode = bodyFindMode(flow.requestBody);
        content = <BodyView body={flow.requestBody} contentType={contentType} emptyText="This request has no body" find={find} />;
      }
      return {
        parts: [
          { id: 'headers', label: `headers ${flow.requestHeaders.length}` },
          { id: 'query', label: `query ${query.length}` },
          { id: 'body', label: formBody !== null ? 'body · form' : bodyLabel(flow.requestBody, contentType) },
          { id: 'raw', label: 'raw' },
        ],
        part,
        onPart: (id) => setParts({ request: id as RequestPart }),
        content,
        findMode,
        what: part,
      };
    }
    case 'response': {
      const part = parts.response;
      let content: ReactNode;
      let findMode: FindMode = 'none';
      if (flow.state === 'failed') content = <EmptyState>The flow failed: {flow.error ?? 'unknown error'}</EmptyState>;
      else if (flow.status === null) content = <EmptyState>Waiting for the answer…</EmptyState>;
      else if (part === 'headers') {
        findMode = 'filter';
        content = <KeyValueTable rows={flow.responseHeaders} empty="No response headers" {...find.table} />;
      } else if (part === 'body') {
        findMode = bodyFindMode(flow.responseBody);
        content = <BodyView body={flow.responseBody} contentType={flow.responseContentType} emptyText="This response has no body" find={find} />;
      } else if (part === 'raw') {
        findMode = 'step';
        content = <CodeView value={rawResponse(flow)} language="http" {...find.code} />;
      } else content = flow.responseBody?.text ? <JsonTree text={flow.responseBody.text} /> : <EmptyState>No JSON body</EmptyState>;
      return {
        parts: [
          { id: 'headers', label: `headers ${flow.responseHeaders.length}` },
          { id: 'body', label: bodyLabel(flow.responseBody, flow.responseContentType) },
          { id: 'tree', label: 'tree' },
          { id: 'raw', label: 'raw' },
        ],
        part,
        onPart: (id) => setParts({ response: id as ResponsePart }),
        content,
        findMode,
        what: part,
      };
    }
  }
}

/** Cmd/Ctrl+F anywhere inside a pane opens that pane's find box instead of the find row. */
function findShortcut(find: PaneFind) {
  return (e: React.KeyboardEvent) => {
    if ((e.metaKey || e.ctrlKey) && e.key === 'f') {
      e.preventDefault();
      e.stopPropagation();
      find.focus();
    }
  };
}

interface PaneProps {
  flow: FlowDetail;
  applied: AppliedRule[];
  tabs: { id: TopTab; label: string }[];
  tab: TopTab;
  onTab: (tab: TopTab) => void;
  parts: Parts;
  setParts: (patch: Partial<Parts>) => void;
  find: PaneFind;
}

/** A row of tabs, the parts of the chosen one with the find box, and what the part holds. */
function Pane({ flow, applied, tabs, tab, onTab, parts, setParts, find }: PaneProps) {
  const shown = show(tab, flow, applied, parts, setParts, find);
  const paneId = useId().replace(/:/g, '');
  const panelId = `${paneId}-panel`;
  const partPanelId = `${paneId}-part`;
  return (
    // tabIndex lets a click anywhere in the pane give it keyboard focus, so the shortcut works.
    <div className="flex h-full min-h-0 flex-col bg-panel outline-none" tabIndex={-1} onKeyDown={findShortcut(find)}>
      <div className="shrink-0 overflow-x-auto border-b border-line px-4">
        <Tabs variant="underline" tabs={tabs} value={tab} onChange={onTab} panelId={panelId} label="Sections of the flow" />
      </div>
      <div role="tabpanel" id={panelId} aria-labelledby={`${panelId}-tab-${tab}`} className="flex min-h-0 flex-1 flex-col">
        <div className="flex h-9 shrink-0 items-center gap-3.5 px-4">
          <div className="min-w-0 flex-1 overflow-x-auto">{shown.parts && <Tabs tabs={shown.parts} value={shown.part!} onChange={shown.onPart!} panelId={partPanelId} label={`Parts of ${tab}`} />}</div>
          <FindBox find={find} mode={shown.findMode} what={shown.what} />
        </div>
        {shown.parts ? (
          <div role="tabpanel" id={partPanelId} aria-labelledby={`${partPanelId}-tab-${shown.part!}`} className="min-h-0 flex-1">
            {shown.content}
          </div>
        ) : (
          <div className="min-h-0 flex-1">{shown.content}</div>
        )}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- what stands above the tabs

/** A rule's name, in the weight and colour of something Proxyboy did. */
function RuleName({ children }: { children: ReactNode }) {
  return <span className="font-mono font-semibold [overflow-wrap:anywhere] text-signal-fg">{children}</span>;
}

/** One sentence on what a rule did to the flow. A rule deleted since is named by its tool only. */
function bannerText(flow: FlowDetail, rule: AppliedRule): ReactNode {
  const name = rule.found ? <RuleName>{ruleTitle(rule.found)}</RuleName> : null;
  switch (rule.tool) {
    case 'mock':
      return name ? <>Answered by the mock {name}.</> : 'Answered by a mock.';
    case 'redirect': {
      const to = flow.upstreamUrl ? <span className="selectable font-mono [overflow-wrap:anywhere]">{flow.upstreamUrl}</span> : 'the same address';
      return name ? (
        <>
          Sent to {to} by the redirect {name}.
        </>
      ) : (
        <>Sent to {to} by a redirect.</>
      );
    }
    case 'script': {
      if (rule.found?.tool !== 'script') return 'Changed by a script.';
      const { answerWithoutServer, runOnRequest, runOnResponse } = rule.found.rule;
      if (answerWithoutServer) return <>Answered by {name} without the server.</>;
      const when = runOnRequest && runOnResponse ? 'on the way out and on the way back' : runOnRequest ? 'on the way out' : 'on the way back';
      return (
        <>
          Changed by the script {name} {when}.
        </>
      );
    }
    case 'expose': {
      const port = rule.found?.tool === 'expose' ? rule.found.rule.localPort : null;
      const asked = flow.requestedUrl ? (
        <>
          , as <span className="selectable font-mono [overflow-wrap:anywhere]">{flow.requestedUrl}</span>
        </>
      ) : null;
      return port !== null ? (
        <>
          Came in through port <RuleName>:{port}</RuleName>
          {asked}.
        </>
      ) : (
        <>Came in through an exposed port{asked}.</>
      );
    }
  }
}

function Banners({ flow, applied }: { flow: FlowDetail; applied: AppliedRule[] }) {
  return (
    <>
      {applied.map((rule, index) => (
        <div key={index} className="flex shrink-0 flex-wrap items-center gap-2.5 border-b border-line bg-signal-bg px-4 py-[9px] text-[12px]">
          <span className="min-w-0 flex-1 basis-[220px]">{bannerText(flow, rule)}</span>
          {rule.found && (
            <Button variant="signal" size="sm" className="rounded-[4px]" onClick={() => openTool(rule.tool, rule.ruleId)}>
              Open rule
            </Button>
          )}
        </div>
      ))}
    </>
  );
}

function Action({ verb, what, onClick }: { verb: string; what?: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="flex h-[26px] shrink-0 items-center gap-[7px] rounded-[5px] border border-strong bg-raised px-[9px] font-mono text-[11px] hover:bg-raised-hover active:bg-raised-active">
      <span className="font-semibold">{verb}</span>
      {what && <span className="text-faint">{what}</span>}
    </button>
  );
}

/** What can be done with the flow. A tool that already touched it opens the rule that did. */
function Actions({ flow, applied }: { flow: FlowDetail; applied: AppliedRule[] }) {
  const ruleOf = (tool: RuleTool) => applied.find((rule) => rule.tool === tool && rule.found);
  const mock = ruleOf('mock');
  const redirect = ruleOf('redirect');
  const script = ruleOf('script');
  return (
    <>
      <Action verb="mock" what={mock ? 'edit rule' : 'this answer'} onClick={() => (mock ? openTool('mock', mock.ruleId) : void mockFromFlow(flow))} />
      <Action verb="redirect" what={redirect ? 'edit rule' : 'this host'} onClick={() => (redirect ? openTool('redirect', redirect.ruleId) : redirectFromFlow(flow))} />
      <Action verb="script" what={script ? 'edit rule' : undefined} onClick={() => (script ? openTool('script', script.ruleId) : scriptFromFlow(flow))} />
      <Action verb="diff" what="with…" onClick={() => void diffWith(flow)} />
    </>
  );
}

/** `12:04:11.208 · 167 ms · 4.4 KB · from 192.168.1.44 (Pixel 8)` */
function useMeta(flow: FlowDetail): string {
  const device = useDevices((s) => s.list?.devices.find((d) => d.ip === flow.client)?.name);
  const outcome = flow.state === 'pending' ? ['pending'] : [formatDuration(flow.durationMs), formatBytes(flow.responseSize)];
  return [formatClock(flow.startedAt), ...outcome, `from ${flow.client}${device ? ` (${device})` : ''}`].filter(Boolean).join(' · ');
}

function Identity({ flow, applied }: { flow: FlowDetail; applied: AppliedRule[] }) {
  return (
    <div className="flex shrink-0 items-center gap-2 font-mono text-[12px]">
      <span className="text-faint">#{flow.id}</span>
      <span className="font-semibold">{flow.method}</span>
      {flow.state === 'failed' ? <span className="font-semibold text-err">ERR</span> : <span className={cx('font-semibold', statusColor(flow.status))}>{flow.status ?? '…'}</span>}
      {applied.map((rule, index) => (
        <Tag key={index}>{rule.tool}</Tag>
      ))}
    </div>
  );
}

/** Puts the inspector away; choosing a row brings it back. */
function CloseInspector({ className }: { className?: string }) {
  const closeDetail = useUi((s) => s.closeDetail);
  return (
    <IconButton label="Close the inspector" onClick={closeDetail} className={cx('h-6 w-6 shrink-0', className)}>
      <X size={14} />
    </IconButton>
  );
}

/** Beside the table: the flow's identity, its whole URL, and a line of facts. */
function Header({ flow, applied }: { flow: FlowDetail; applied: AppliedRule[] }) {
  const meta = useMeta(flow);
  return (
    <div className="flex shrink-0 flex-col gap-2 border-b border-line px-4 py-3.5">
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1 overflow-hidden">
          <Identity flow={flow} applied={applied} />
        </div>
        {/* Pulled up and right so the button's box does not make the row taller or sit in from the edge. */}
        <CloseInspector className="-my-1 -mr-1.5" />
      </div>
      <div className="selectable max-h-[96px] overflow-y-auto font-mono text-[14px] font-medium [overflow-wrap:anywhere]">{flow.url}</div>
      <div className="font-mono text-[11px] text-faint">{meta}</div>
      {flow.error && <div className="selectable font-mono text-[11px] text-err [overflow-wrap:anywhere]">{flow.error}</div>}
    </div>
  );
}

/** Below the table there is width to spare and little height: the same, on one line. */
function HeaderLine({ flow, applied }: { flow: FlowDetail; applied: AppliedRule[] }) {
  const meta = useMeta(flow);
  return (
    <div className="@container flex shrink-0 items-center gap-3 border-b border-line px-4 py-2">
      <Identity flow={flow} applied={applied} />
      <div className={cx('selectable min-w-0 flex-1 truncate font-mono text-[12px] font-medium', flow.state === 'failed' && 'text-err')} title={flow.error ? `${flow.url}\n${flow.error}` : flow.url}>
        {flow.url}
      </div>
      <div className="hidden shrink-0 font-mono text-[11px] text-faint @min-[1100px]:block">{meta}</div>
      <div className="flex shrink-0 gap-1.5">
        <Actions flow={flow} applied={applied} />
      </div>
      <CloseInspector className="-mr-1.5" />
    </div>
  );
}

// ---------------------------------------------------------------- the inspector

const REQUEST_SCOPES: SearchScope[] = ['any', 'requestHeader', 'requestBody'];
const RESPONSE_SCOPES: SearchScope[] = ['any', 'responseHeader', 'responseBody'];
/** In two panes, everything but the answer is on the left. */
const LEFT_TABS = TOP_TABS.filter((tab) => tab.id !== 'response');
const RIGHT_TABS = TOP_TABS.filter((tab) => tab.id === 'response');

function FlowInspector({ flow }: { flow: FlowDetail }) {
  const stacked = useUi((s) => s.detailLayout === 'right');
  const rules = useApp((s) => s.rules);
  const applied = useMemo(() => appliedRules(flow, rules), [flow, rules]);
  /** The tab shown in one column, and the left pane's tab when there are two. */
  const [tab, setTab] = useState<TopTab>('response');
  const [leftTab, setLeftTab] = useState<TopTab>('request');
  const [parts, setPartsState] = useState<Parts>({ request: 'headers', response: 'body', cookies: 'sent' });
  const setParts = useCallback((patch: Partial<Parts>) => setPartsState((current) => ({ ...current, ...patch })), []);
  const requestFind = usePaneFind(flow.id, REQUEST_SCOPES);
  const responseFind = usePaneFind(flow.id, RESPONSE_SCOPES);

  const chooseTab = (next: TopTab) => {
    setTab(next);
    if (next !== 'response') setLeftTab(next);
  };

  // A search inside headers or bodies names where its hits are: show that part, where
  // the pane's find box (seeded with the same text) has them marked.
  const searched = useUi((s) => {
    const text = activeTextFilter(s);
    return text.enabled && text.text.trim() ? text.field : null;
  });
  useEffect(() => {
    if (searched === 'requestHeader' || searched === 'requestBody') {
      setTab('request');
      setLeftTab('request');
      setParts({ request: searched === 'requestHeader' ? 'headers' : 'body' });
    } else if (searched === 'responseHeader' || searched === 'responseBody') {
      setTab('response');
      setParts({ response: searched === 'responseHeader' ? 'headers' : 'body' });
    }
  }, [searched, setParts]);

  const shared = { flow, applied, parts, setParts };
  return (
    <div className="flex h-full min-h-0 flex-col bg-panel">
      {stacked ? <Header flow={flow} applied={applied} /> : <HeaderLine flow={flow} applied={applied} />}
      <Banners flow={flow} applied={applied} />
      {stacked && (
        <div className="flex shrink-0 flex-wrap gap-1.5 border-b border-line px-4 py-2.5">
          <Actions flow={flow} applied={applied} />
        </div>
      )}
      <div className="min-h-0 flex-1">
        {stacked ? (
          <Pane {...shared} tabs={TOP_TABS} tab={tab} onTab={chooseTab} find={tab === 'response' ? responseFind : requestFind} />
        ) : (
          <Splitter
            direction="row"
            fixed="first"
            initial={520}
            min={240}
            minOther={240}
            storageKey="inspector-panes"
            first={<Pane {...shared} tabs={LEFT_TABS} tab={leftTab} onTab={chooseTab} find={requestFind} />}
            second={<Pane {...shared} tabs={RIGHT_TABS} tab="response" onTab={chooseTab} find={responseFind} />}
          />
        )}
      </div>
    </div>
  );
}

export function Inspector() {
  const focusedId = useUi((s) => s.focusedId);
  // Null for a trace line too: lines share the flows' id sequence, and have their own screen.
  const flow = useFlowDetail(focusedId);
  if (!flow) {
    return (
      <div className="h-full bg-panel">
        <EmptyState>Select a flow to inspect it</EmptyState>
      </div>
    );
  }
  return <FlowInspector flow={flow} />;
}
