import type { BodyData, FlowDetail, Header } from './types';

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined) return '';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10240 ? 1 : 0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

export function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return '';
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${(ms / 1000).toFixed(2)} s`;
}

export function formatClock(epochMs: number): string {
  const d = new Date(epochMs);
  const pad = (n: number, width = 2) => String(n).padStart(width, '0');
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
}

export function headerValue(headers: Header[], name: string): string | null {
  const lower = name.toLowerCase();
  return headers.find((h) => h.name.toLowerCase() === lower)?.value ?? null;
}

/** `http` is a raw HTTP message: start line, headers, blank line, body. */
export type BodyLanguage = 'json' | 'xml' | 'html' | 'javascript' | 'css' | 'http' | 'text';

export function languageFor(contentType: string | null, text: string | null): BodyLanguage {
  const type = (contentType ?? '').toLowerCase();
  if (type.includes('json')) return 'json';
  if (type.includes('html')) return 'html';
  if (type.includes('xml')) return 'xml';
  if (type.includes('javascript') || type.includes('ecmascript')) return 'javascript';
  if (type.includes('css')) return 'css';
  // Servers often mislabel JSON as text/plain.
  const head = text?.trimStart()[0];
  if (head === '{' || head === '[') return 'json';
  return 'text';
}

/** Pretty-prints JSON; returns the input untouched when it does not parse. */
export function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2);
  } catch {
    return text;
  }
}

export function prettyBody(text: string, language: BodyLanguage): string {
  return language === 'json' ? prettyJson(text) : text;
}

export function parseQuery(url: string): Header[] {
  try {
    return [...new URL(url).searchParams.entries()].map(([name, value]) => ({ name, value }));
  } catch {
    return [];
  }
}

export function parseCookies(headers: Header[], kind: 'request' | 'response'): Header[] {
  const out: Header[] = [];
  for (const h of headers) {
    const name = h.name.toLowerCase();
    if (kind === 'request' && name === 'cookie') {
      for (const part of h.value.split(';')) {
        const eq = part.indexOf('=');
        if (eq > 0) out.push({ name: part.slice(0, eq).trim(), value: part.slice(eq + 1).trim() });
      }
    }
    if (kind === 'response' && name === 'set-cookie') {
      const eq = h.value.indexOf('=');
      if (eq > 0) out.push({ name: h.value.slice(0, eq).trim(), value: h.value.slice(eq + 1).trim() });
    }
  }
  return out;
}

export function parseForm(text: string): Header[] {
  return [...new URLSearchParams(text).entries()].map(([name, value]) => ({ name, value }));
}

export function bodyText(body: BodyData | null): string {
  if (!body) return '';
  if (body.text !== null) return body.text;
  return body.base64 ? `<binary data, ${formatBytes(body.size)}>` : '';
}

export function rawRequest(flow: FlowDetail): string {
  const head = `${flow.method} ${flow.path} ${flow.httpVersion}`;
  const headers = flow.requestHeaders.map((h) => `${h.name}: ${h.value}`).join('\n');
  return `${head}\n${headers}\n\n${bodyText(flow.requestBody)}`;
}

export function rawResponse(flow: FlowDetail): string {
  if (flow.status === null) return '';
  const head = `${flow.httpVersion} ${flow.status}${flow.statusText ? ` ${flow.statusText}` : ''}`;
  const headers = flow.responseHeaders.map((h) => `${h.name}: ${h.value}`).join('\n');
  return `${head}\n${headers}\n\n${bodyText(flow.responseBody)}`;
}

/** Response as an editable mock file: status line, headers, blank line, body. */
export function toHttpMessage(flow: FlowDetail): string {
  // Lengths and encodings are recomputed by the proxy when the mock is served.
  const skip = new Set(['content-length', 'content-encoding', 'transfer-encoding', 'connection']);
  const headers = flow.responseHeaders.filter((h) => !skip.has(h.name.toLowerCase()));
  const body = flow.responseBody?.text ?? '';
  const language = languageFor(flow.responseContentType, body);
  return [
    `HTTP/1.1 ${flow.status ?? 200} ${flow.statusText ?? 'OK'}`,
    ...headers.map((h) => `${h.name}: ${h.value}`),
    '',
    prettyBody(body, language),
  ].join('\n');
}

function shellQuote(value: string): string {
  return `'${value.replace(/'/g, `'\\''`)}'`;
}

export function toCurl(flow: FlowDetail): string {
  const parts = [`curl -X ${flow.method} ${shellQuote(flow.url)}`];
  // curl sets these itself; repeating them breaks compressed or resized requests.
  const skip = new Set(['host', 'content-length', 'accept-encoding', 'connection']);
  for (const h of flow.requestHeaders) {
    if (h.name.startsWith(':') || skip.has(h.name.toLowerCase())) continue;
    parts.push(`-H ${shellQuote(`${h.name}: ${h.value}`)}`);
  }
  if (flow.requestBody?.text) parts.push(`--data-raw ${shellQuote(flow.requestBody.text)}`);
  parts.push('--compressed');
  return parts.join(' \\\n  ');
}

export function newId(): string {
  return crypto.randomUUID().replace(/-/g, '').slice(0, 12);
}
