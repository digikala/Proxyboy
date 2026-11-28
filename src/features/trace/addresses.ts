// Where an app sends a trace line.

/** The proxy's own host: answered by the proxy itself, so only for traffic that goes through it. */
export const TRACE_HOST = 'proxyboy.gate';
/** The page that takes a trace line, on that host and on the proxy's own port. */
export const TRACE_PATH = '/trace';

/** For an app or page whose traffic goes through the proxy. */
export const TRACE_URL_VIA_PROXY = `http://${TRACE_HOST}${TRACE_PATH}`;

/** For code on this Mac that does not use the proxy. */
export function localTraceUrl(port: number): string {
  return `http://127.0.0.1:${port}${TRACE_PATH}`;
}

/** The snippet under "Send a line from your app". */
export const TRACE_SNIPPET = `fetch('${TRACE_URL_VIA_PROXY}', {
  method: 'POST',
  body: JSON.stringify({ message, level, tag, data })
})`;
