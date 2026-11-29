//! Where an app sends a trace line. Port of `src/features/trace/addresses.ts`.

/// The proxy's own host: answered by the proxy itself, so only for traffic that goes through it.
pub const TRACE_HOST: &str = "proxyboy.gate";
/// The page that takes a trace line, on that host and on the proxy's own port.
pub const TRACE_PATH: &str = "/trace";

/// For an app or page whose traffic goes through the proxy.
pub const TRACE_URL_VIA_PROXY: &str = "http://proxyboy.gate/trace";

/// For code on this Mac that does not use the proxy.
pub fn local_trace_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}{TRACE_PATH}")
}

/// The snippet under "Send a line from your app".
pub const TRACE_SNIPPET: &str = "fetch('http://proxyboy.gate/trace', {
  method: 'POST',
  body: JSON.stringify({ message, level, tag, data })
})";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_follow_the_host_and_path() {
        assert_eq!(
            TRACE_URL_VIA_PROXY,
            format!("http://{TRACE_HOST}{TRACE_PATH}")
        );
        assert_eq!(local_trace_url(9090), "http://127.0.0.1:9090/trace");
        assert!(TRACE_SNIPPET.contains(TRACE_URL_VIA_PROXY));
    }
}
