// Addresses of a exposed port as a phone sees them. The same rules are built into
// the engine (crates/proxy-core/src/rules/path_target.rs and the /proxyboy.gate/pair page).

/** `http://<address>:<port>`: where a device sends its requests. */
export function endpointUrl(address: string, port: number): string {
  const host = address.includes(':') && !address.startsWith('[') ? `[${address}]` : address;
  return `http://${host}:${port}`;
}

/**
 * The address a device asks for to pair, which is what the QR code holds. The answer
 * is JSON: `{ "ok": true, "endpoint": "http://<address>:<port>", "device": "<its IP>" }`.
 * An app may add `&name=<what to call the device>`.
 */
export function pairingUrl(address: string, port: number, token: string): string {
  return `${endpointUrl(address, port)}/proxyboy.gate/pair?token=${encodeURIComponent(token)}`;
}
