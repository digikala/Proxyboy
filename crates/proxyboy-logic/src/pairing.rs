//! Addresses of an exposed port as a phone sees them. Port of `src/lib/pairing.ts`.
//! The same rules are built into the engine (`crates/proxyboy-core/src/rules/path_target.rs`
//! and the `/proxyboy.gate/pair` page).

/// JavaScript's `encodeURIComponent`.
fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// `http://<address>:<port>`: where a device sends its requests.
pub fn endpoint_url(address: &str, port: u16) -> String {
    let host = if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]")
    } else {
        address.to_string()
    };
    format!("http://{host}:{port}")
}

/// The address a device asks for to pair, which is what the QR code holds. The answer
/// is JSON: `{ "ok": true, "endpoint": "http://<address>:<port>", "device": "<its IP>" }`.
/// An app may add `&name=<what to call the device>`.
pub fn pairing_url(address: &str, port: u16, token: &str) -> String {
    format!(
        "{}/proxyboy.gate/pair?token={}",
        endpoint_url(address, port),
        encode_uri_component(token)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_brackets_an_ipv6_address() {
        assert_eq!(endpoint_url("192.168.1.5", 8888), "http://192.168.1.5:8888");
        assert_eq!(endpoint_url("fe80::1", 8888), "http://[fe80::1]:8888");
        assert_eq!(endpoint_url("[::1]", 8888), "http://[::1]:8888");
    }

    #[test]
    fn pairing_url_encodes_the_token() {
        assert_eq!(
            pairing_url("10.0.0.2", 9090, "a b/c"),
            "http://10.0.0.2:9090/proxyboy.gate/pair?token=a%20b%2Fc"
        );
        assert_eq!(
            pairing_url("10.0.0.2", 9090, "abc-1_2.~"),
            "http://10.0.0.2:9090/proxyboy.gate/pair?token=abc-1_2.~"
        );
    }
}
