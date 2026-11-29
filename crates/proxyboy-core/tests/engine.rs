//! End-to-end tests: real listeners on loopback, a real HTTP client, real origin servers.

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hudsucker::rcgen::generate_simple_self_signed;
use hudsucker::rustls::crypto::aws_lc_rs;
use hudsucker::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use hudsucker::rustls::ServerConfig;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ServerBuilder;
use proxyboy_core::flow::{FlowSource, FlowState, FlowTag};
use proxyboy_core::rules::matcher::{MatchMode, Matcher};
use proxyboy_core::rules::{
    ExposedPort, ExposedTarget, MockRule, MockTarget, RedirectRule, ScriptRule,
};
use proxyboy_core::{Engine, FlowSummary, Rules, SearchScope, Settings, TraceLevel};
use serde_json::Value;
use std::convert::Infallible;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

// ---------------------------------------------------------------- origin servers

struct Origin {
    addr: SocketAddr,
    hits: Arc<AtomicUsize>,
    /// PEM of the self-signed certificate, for TLS origins.
    cert_pem: Option<String>,
}

impl Origin {
    fn port(&self) -> u16 {
        self.addr.port()
    }
    fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

async fn echo(
    name: &'static str,
    req: Request<hyper::body::Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let (parts, body) = req.into_parts();
    let body = body
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let header = |key: &str| {
        parts
            .headers
            .get(key)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };

    if parts.uri.path() == "/gzip" {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder
            .write_all(br#"{"compressed":true,"note":"hello from gzip"}"#)
            .unwrap();
        return Ok(Response::builder()
            .header("content-type", "application/json")
            .header("content-encoding", "gzip")
            .body(Full::new(Bytes::from(encoder.finish().unwrap())))
            .unwrap());
    }
    if parts.uri.path() == "/redirect" {
        return Ok(Response::builder()
            .status(302)
            .header("location", "/landed?from=redirect")
            .header(
                "set-cookie",
                "session=abc; Path=/; Domain=example.com; Secure; HttpOnly",
            )
            .header("set-cookie", "theme=dark; SameSite=None; Secure")
            .body(Full::new(Bytes::new()))
            .unwrap());
    }
    if parts.uri.path() == "/missing" {
        return Ok(Response::builder()
            .status(404)
            .header("content-type", "text/plain")
            .body(Full::new(Bytes::from("nope")))
            .unwrap());
    }

    let json = serde_json::json!({
        "server": name,
        "method": parts.method.as_str(),
        "path": parts.uri.path(),
        "query": parts.uri.query().unwrap_or(""),
        "host": header("host"),
        "xTest": header("x-test"),
        "xProxyboyTarget": header("x-proxyboy-target"),
        "connection": header("proxy-connection"),
        "body": String::from_utf8_lossy(&body),
    });
    Ok(Response::builder()
        .header("content-type", "application/json")
        .header("x-origin", name)
        .body(Full::new(Bytes::from(json.to_string())))
        .unwrap())
}

async fn spawn_origin(name: &'static str, tls: bool) -> Origin {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));

    let (acceptor, cert_pem) = if tls {
        let key = generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![key.cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.signing_key.serialize_der())),
            )
            .unwrap();
        (
            Some(TlsAcceptor::from(Arc::new(config))),
            Some(key.cert.pem()),
        )
    } else {
        (None, None)
    };

    let counter = Arc::clone(&hits);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let counter = Arc::clone(&counter);
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let service = service_fn(move |req| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    echo(name, req)
                });
                let server = ServerBuilder::new(TokioExecutor::new());
                match acceptor {
                    Some(acceptor) => {
                        if let Ok(stream) = acceptor.accept(stream).await {
                            let _ = server.serve_connection(TokioIo::new(stream), service).await;
                        }
                    }
                    None => {
                        let _ = server.serve_connection(TokioIo::new(stream), service).await;
                    }
                }
            });
        }
    });

    Origin {
        addr,
        hits,
        cert_pem,
    }
}

// ---------------------------------------------------------------- engine + client helpers

struct Harness {
    engine: Arc<Engine>,
    port: u16,
    _dir: tempfile::TempDir,
}

/// A port for a listener the test will open itself.
///
/// Tests run in parallel in one process, and probing for a free port by binding and
/// releasing it proved unreliable here: the engine's own bind a moment later sometimes
/// failed with "address in use". So ports are simply dealt out from a counter, without
/// touching them, from a range below the one the OS assigns from (49152 and up on
/// macOS), where the test origins and all outgoing connections get theirs.
async fn free_port() -> u16 {
    use std::sync::atomic::AtomicU32;
    use std::sync::OnceLock;
    const FIRST: u32 = 20_000;
    const SPAN: u32 = 25_000;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    static OFFSET: OnceLock<u32> = OnceLock::new();
    // A different stretch of the range on every run, so back-to-back runs do not reuse
    // ports whose old connections are still winding down.
    let offset = *OFFSET.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
            % SPAN
    });
    (FIRST + (offset + NEXT.fetch_add(1, Ordering::Relaxed)) % SPAN) as u16
}

async fn start(settings: Settings, rules: Rules) -> Harness {
    // The dealt port is almost always free; if something unrelated holds it, take the next.
    for _ in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let port = free_port().await;
        let engine = Engine::new(
            dir.path(),
            Settings {
                port,
                allow_lan: false,
                ..settings.clone()
            },
            rules.clone(),
        )
        .unwrap();
        let status = engine.start().await;
        if status.running {
            return Harness {
                engine,
                port,
                _dir: dir,
            };
        }
        assert!(
            status
                .error
                .as_deref()
                .is_some_and(|e| e.contains("already in use")),
            "proxy failed to start: {:?}",
            status.error
        );
    }
    panic!("no free port for the proxy after 5 attempts");
}

impl Harness {
    /// A client that sends everything through the proxy and trusts its root certificate.
    fn client(&self) -> reqwest::Client {
        self.client_builder()
            .add_root_certificate(
                reqwest::Certificate::from_pem(self.engine.ca().cert_pem.as_bytes()).unwrap(),
            )
            .build()
            .unwrap()
    }

    fn client_builder(&self) -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{}", self.port)).unwrap())
            .timeout(Duration::from_secs(10))
    }

    /// Waits until exactly `count` flows exist and all have settled.
    async fn flows(&self, count: usize) -> Vec<FlowSummary> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let flows = self.engine.store().snapshot();
            if flows.len() == count && flows.iter().all(|f| f.state != FlowState::Pending) {
                return flows;
            }
            assert!(
                Instant::now() < deadline,
                "expected {count} settled flows, have {flows:#?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn direct_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

fn wildcard(url: String) -> Matcher {
    Matcher {
        url,
        method: "ANY".into(),
        mode: MatchMode::Wildcard,
        include_subpaths: false,
    }
}

fn mock_file(url: String, path: &std::path::Path, delay_ms: u64) -> MockRule {
    MockRule {
        id: "local".into(),
        name: "local".into(),
        enabled: true,
        matcher: wildcard(url),
        delay_ms,
        target: MockTarget::File {
            path: path.to_string_lossy().into_owned(),
            managed: false,
        },
    }
}

fn exposed_port(local_port: u16, origin: &Origin, preserve_host: bool) -> ExposedPort {
    ExposedPort {
        id: "rev".into(),
        name: "rev".into(),
        enabled: true,
        local_port,
        remote_host: "127.0.0.1".into(),
        remote_port: origin.port(),
        preserve_host,
        ..ExposedPort::default()
    }
}

// ---------------------------------------------------------------- forward proxy

#[tokio::test]
async fn http_request_is_forwarded_and_captured() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;

    let url = format!("http://127.0.0.1:{}/hello?x=1", origin.port());
    let response = h
        .client()
        .get(&url)
        .header("x-test", "42")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["x-origin"], "A");
    let echoed: Value = response.json().await.unwrap();
    assert_eq!(echoed["path"], "/hello");
    assert_eq!(echoed["query"], "x=1");
    assert_eq!(echoed["xTest"], "42");
    assert_eq!(echoed["host"], format!("127.0.0.1:{}", origin.port()));
    assert_eq!(
        echoed["connection"], "",
        "hop-by-hop headers must not reach the origin"
    );

    let flows = h.flows(1).await;
    let flow = &flows[0];
    assert_eq!(flow.method, "GET");
    assert_eq!(flow.url, url);
    assert_eq!(flow.scheme, "http");
    assert_eq!(flow.path, "/hello?x=1");
    assert_eq!(flow.status, Some(200));
    assert_eq!(flow.state, FlowState::Completed);
    assert_eq!(flow.source, FlowSource::Proxy);
    assert!(flow.tags.is_empty());
    assert!(flow.duration_ms.is_some());
    assert_eq!(
        flow.response_content_type.as_deref(),
        Some("application/json")
    );

    let detail = h.engine.store().detail(flow.id).unwrap();
    assert!(detail
        .request_headers
        .iter()
        .any(|h| h.name == "x-test" && h.value == "42"));
    assert!(detail
        .response_headers
        .iter()
        .any(|h| h.name == "x-origin" && h.value == "A"));
    let body: Value =
        serde_json::from_str(detail.response_body.unwrap().text.as_deref().unwrap()).unwrap();
    assert_eq!(body["server"], "A");
    assert_eq!(detail.status_text.as_deref(), Some("OK"));
    assert!(detail.upstream_url.is_none());
    assert!(detail.requested_url.is_none());
}

#[tokio::test]
async fn request_body_is_forwarded_and_captured() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;

    let response = h
        .client()
        .post(format!("http://127.0.0.1:{}/submit", origin.port()))
        .header("content-type", "application/json")
        .body(r#"{"name":"proxy"}"#)
        .send()
        .await
        .unwrap();
    let echoed: Value = response.json().await.unwrap();
    assert_eq!(echoed["method"], "POST");
    assert_eq!(echoed["body"], r#"{"name":"proxy"}"#);

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.request_size, 16);
    assert_eq!(
        flow.request_content_type.as_deref(),
        Some("application/json")
    );
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(
        detail.request_body.unwrap().text.as_deref(),
        Some(r#"{"name":"proxy"}"#)
    );
}

#[tokio::test]
async fn https_is_decrypted_with_the_root_certificate() {
    let origin = spawn_origin("TLS", true).await;
    // The test origin is self-signed, so upstream verification is off for this test.
    let h = start(
        Settings {
            ignore_upstream_cert_errors: true,
            ..Settings::default()
        },
        Rules::default(),
    )
    .await;

    let url = format!("https://localhost:{}/secure?token=abc", origin.port());
    let response = h.client().get(&url).send().await.unwrap();
    assert_eq!(response.status(), 200);
    let echoed: Value = response.json().await.unwrap();
    assert_eq!(echoed["server"], "TLS");
    assert_eq!(echoed["path"], "/secure");

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.url, url);
    assert_eq!(flow.scheme, "https");
    assert_eq!(flow.host, format!("localhost:{}", origin.port()));
    assert_eq!(flow.status, Some(200));
    assert_eq!(
        flow.http_version, "HTTP/2",
        "the intercepted side negotiates HTTP/2 with capable clients"
    );
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert!(detail
        .response_body
        .unwrap()
        .text
        .unwrap()
        .contains("\"server\":\"TLS\""));
}

#[tokio::test]
async fn client_that_does_not_trust_the_root_certificate_is_refused() {
    let origin = spawn_origin("TLS", true).await;
    let h = start(
        Settings {
            ignore_upstream_cert_errors: true,
            ..Settings::default()
        },
        Rules::default(),
    )
    .await;

    // No add_root_certificate: this client has never heard of the Proxyboy CA.
    let untrusting = h.client_builder().build().unwrap();
    let result = untrusting
        .get(format!("https://localhost:{}/secure", origin.port()))
        .send()
        .await;
    assert!(
        result.is_err(),
        "interception must not be silently accepted"
    );
    assert_eq!(origin.hits(), 0);
}

#[tokio::test]
async fn untrusted_upstream_certificate_fails_the_request() {
    let origin = spawn_origin("TLS", true).await;
    let h = start(Settings::default(), Rules::default()).await;

    let response = h
        .client()
        .get(format!("https://localhost:{}/secure", origin.port()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 502);
    assert!(response
        .text()
        .await
        .unwrap()
        .starts_with("Proxyboy: Could not reach localhost"));
    assert_eq!(origin.hits(), 0);

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.state, FlowState::Failed);
    assert!(
        flow.error
            .as_deref()
            .unwrap()
            .to_lowercase()
            .contains("certificate"),
        "error was {:?}",
        flow.error
    );
}

#[tokio::test]
async fn gzip_passes_through_and_is_decoded_for_display() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;

    // reqwest decodes gzip itself, proving the proxy relayed valid compressed bytes.
    let body: Value = h
        .client()
        .get(format!("http://127.0.0.1:{}/gzip", origin.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["compressed"], true);

    let flow = &h.flows(1).await[0];
    let detail = h.engine.store().detail(flow.id).unwrap();
    let captured = detail.response_body.unwrap();
    assert_eq!(
        captured.text.as_deref(),
        Some(r#"{"compressed":true,"note":"hello from gzip"}"#)
    );
    assert!(!captured.truncated);
}

#[tokio::test]
async fn captured_traffic_can_be_searched_by_part() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;
    let client = h.client();
    let base = format!("http://127.0.0.1:{}", origin.port());
    client.get(format!("{base}/plain")).send().await.unwrap();
    client
        .post(format!("{base}/submit"))
        .header("x-test", "Needle-In-Header")
        .body("the NEEDLE in the request body")
        .send()
        .await
        .unwrap();
    client.get(format!("{base}/gzip")).send().await.unwrap();
    let ids: Vec<u64> = h.flows(3).await.iter().map(|f| f.id).collect();
    let store = h.engine.store();

    assert_eq!(
        store.search("needle", SearchScope::RequestBody),
        vec![ids[1]]
    );
    assert_eq!(
        store.search("needle-in-header", SearchScope::RequestHeader),
        vec![ids[1]]
    );
    // The origin echoes the request body, so the response of the same flow matches too.
    assert_eq!(
        store.search("NEEDLE in the request", SearchScope::ResponseBody),
        vec![ids[1]]
    );
    // Found inside the gzip-compressed response.
    assert_eq!(
        store.search("hello from gzip", SearchScope::ResponseBody),
        vec![ids[2]]
    );
    // The test origin sets x-origin on its echo responses only, not on /gzip.
    assert_eq!(
        store.search("x-origin: a", SearchScope::ResponseHeader),
        vec![ids[0], ids[1]]
    );
    assert_eq!(store.search("/gzip", SearchScope::Any), vec![ids[2]]);
    assert!(store.search("not anywhere", SearchScope::Any).is_empty());
    assert!(
        store.search("   ", SearchScope::Any).is_empty(),
        "an empty query matches nothing"
    );
}

#[tokio::test]
async fn unreachable_server_is_a_502_with_the_reason() {
    let h = start(Settings::default(), Rules::default()).await;
    // Port 1 is privileged and unused, so the refusal does not depend on what the
    // other tests (which run in parallel and grab free ports) happen to be listening on.
    let response = h.client().get("http://127.0.0.1:1/x").send().await.unwrap();
    assert_eq!(response.status(), 502);
    let text = response.text().await.unwrap();
    assert!(text.contains("Could not reach 127.0.0.1:1"), "{text}");

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.state, FlowState::Failed);
    assert!(flow.status.is_none());
    assert!(
        flow.error
            .as_deref()
            .unwrap()
            .to_lowercase()
            .contains("refused"),
        "error was {:?}",
        flow.error
    );
}

#[tokio::test]
async fn paused_capture_still_proxies() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;
    h.engine.store().set_capturing(false);

    let response = h
        .client()
        .get(format!("http://127.0.0.1:{}/quiet", origin.port()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(origin.hits(), 1);
    assert!(h.engine.store().is_empty());
}

#[tokio::test]
async fn store_keeps_only_the_newest_flows() {
    let origin = spawn_origin("A", false).await;
    let h = start(
        Settings {
            max_flows: 3,
            ..Settings::default()
        },
        Rules::default(),
    )
    .await;

    let client = h.client();
    for i in 0..5 {
        client
            .get(format!("http://127.0.0.1:{}/n/{i}", origin.port()))
            .send()
            .await
            .unwrap();
    }
    let flows = h.flows(3).await;
    let paths: Vec<_> = flows.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["/n/2", "/n/3", "/n/4"]);
}

#[tokio::test]
async fn root_certificate_is_downloadable_from_the_proxy() {
    let h = start(Settings::default(), Rules::default()).await;
    let pem = &h.engine.ca().cert_pem;

    // Straight to the proxy port, as a phone's browser would before any proxy is set.
    for page in ["/cert", "/ssl", "/proxyboy-ca.pem"] {
        let direct = direct_client()
            .get(format!("http://127.0.0.1:{}{page}", h.port))
            .send()
            .await
            .unwrap();
        assert_eq!(
            direct.headers()["content-type"],
            "application/x-x509-ca-cert",
            "{page}"
        );
        assert_eq!(
            direct.headers()["content-disposition"],
            "attachment; filename=\"proxyboy-ca.pem\"",
            "{page}"
        );
        assert_eq!(&direct.text().await.unwrap(), pem, "{page}");
    }

    // And through the proxy, by its magic host name, plain or encrypted.
    for url in [
        "http://proxyboy.gate/cert",
        "https://proxyboy.gate/proxyboy-ca.pem",
        "http://proxyboy.gate/ssl",
        "https://proxyboy.gate/ssl",
    ] {
        let via_proxy = h.client().get(url).send().await.unwrap();
        assert_eq!(&via_proxy.text().await.unwrap(), pem, "{url}");
    }

    assert!(
        h.engine.store().is_empty(),
        "the proxy's own pages are not captured"
    );
}

// ---------------------------------------------------------------- trace lines from apps

#[tokio::test]
async fn an_app_can_send_trace_lines_between_its_requests() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;
    let log_url = format!("http://127.0.0.1:{}/trace", h.port);

    // Straight to the proxy port, as a script on this Mac would.
    let reply: Value = direct_client()
        .post(&log_url)
        .body("feature flag is on")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply, serde_json::json!({ "stored": true, "id": 1 }));

    h.client()
        .get(format!("http://127.0.0.1:{}/cart", origin.port()))
        .send()
        .await
        .unwrap();

    // Through the proxy by its magic host name, as an app on a phone would.
    let structured = serde_json::json!({ "message": "cart loaded", "level": "warn", "tag": "cart", "data": { "items": 3 } });
    let reply: Value = h
        .client()
        .post("http://proxyboy.gate/trace")
        .json(&structured)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply["id"], 3);

    let flows = h.flows(1).await;
    assert_eq!(
        flows[0].id, 2,
        "the request sits between the two trace lines"
    );
    let lines = h.engine.store().trace_lines();
    assert_eq!(lines.iter().map(|l| l.id).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(lines[0].message, "feature flag is on");
    assert_eq!(lines[0].level, TraceLevel::Info);
    assert_eq!(
        (
            lines[1].message.as_str(),
            lines[1].level,
            lines[1].tag.as_deref()
        ),
        ("cart loaded", TraceLevel::Warn, Some("cart"))
    );
    assert_eq!(lines[1].data, Some(serde_json::json!({ "items": 3 })));
    assert!(lines[1].client_addr.starts_with("127.0.0.1:"));
}

#[tokio::test]
async fn trace_lines_can_be_sent_over_https_and_from_a_web_page() {
    let h = start(Settings::default(), Rules::default()).await;

    // A page served over HTTPS may only call HTTPS addresses; the proxy answers this one itself.
    let response = h
        .client()
        .post("https://proxyboy.gate/trace?tag=web")
        .body("from a page")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["access-control-allow-origin"], "*");
    assert_eq!(
        h.engine.store().trace_lines()[0].tag.as_deref(),
        Some("web")
    );

    // The browser first asks whether the page may send its request at all.
    let preflight = direct_client()
        .request(
            reqwest::Method::OPTIONS,
            format!("http://127.0.0.1:{}/trace", h.port),
        )
        .header("origin", "https://shop.example")
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "content-type")
        .send()
        .await
        .unwrap();
    assert_eq!(preflight.status(), 204);
    assert_eq!(preflight.headers()["access-control-allow-origin"], "*");
    assert_eq!(
        preflight.headers()["access-control-allow-headers"],
        "content-type"
    );
    assert_eq!(
        preflight.headers()["access-control-allow-private-network"],
        "true"
    );

    assert_eq!(
        h.engine.store().trace_line_count(),
        1,
        "asking for permission is not a trace line"
    );
    assert!(
        h.engine.store().is_empty(),
        "sending a trace line is not captured as a request"
    );
}

#[tokio::test]
async fn trace_lines_are_refused_when_empty_too_large_or_switched_off() {
    let h = start(Settings::default(), Rules::default()).await;
    let log_url = format!("http://127.0.0.1:{}/trace", h.port);
    let client = direct_client();

    let empty = client.get(&log_url).send().await.unwrap();
    assert_eq!(empty.status(), 400);
    assert!(empty
        .text()
        .await
        .unwrap()
        .contains("Send the trace line as the request body"));

    let too_large = client
        .post(&log_url)
        .body("x".repeat(300 * 1024))
        .send()
        .await
        .unwrap();
    assert_eq!(too_large.status(), 413);

    // A line in the address alone is enough.
    assert_eq!(
        client
            .get(format!("{log_url}?message=ping&level=debug"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(h.engine.store().trace_lines()[0].level, TraceLevel::Debug);

    // While capture is paused nothing is kept, and the sender is told.
    h.engine.store().set_capturing(false);
    let paused: Value = client
        .post(&log_url)
        .body("unseen")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(paused["stored"], false);
    h.engine.store().set_capturing(true);

    h.engine
        .apply_settings(Settings {
            accept_trace_lines: false,
            ..h.engine.settings().await
        })
        .await;
    let refused = client.post(&log_url).body("unwanted").send().await.unwrap();
    assert_eq!(refused.status(), 403);
    assert_eq!(
        refused.headers()["access-control-allow-origin"],
        "*",
        "a web page can read why it was refused"
    );
    assert_eq!(h.engine.store().trace_line_count(), 1);
}

#[tokio::test]
async fn trace_lines_are_taken_straight_and_through_the_proxy() {
    let h = start(Settings::default(), Rules::default()).await;
    let structured = serde_json::json!({ "message": "checkout", "level": "error", "tag": "pay", "data": { "step": 2 } });

    let direct = format!("http://127.0.0.1:{}/trace?tag=pay", h.port);
    let reply: Value = direct_client()
        .post(direct)
        .json(&structured)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply, serde_json::json!({ "stored": true, "id": 1 }));
    for url in ["http://proxyboy.gate/trace", "https://proxyboy.gate/trace"] {
        let response = h.client().post(url).body("plain").send().await.unwrap();
        assert_eq!(
            (
                response.status().as_u16(),
                response.headers()["access-control-allow-origin"]
                    .to_str()
                    .unwrap()
            ),
            (200, "*"),
            "{url}"
        );
    }

    let lines = h.engine.store().trace_lines();
    assert_eq!(lines.len(), 3);
    assert_eq!(
        (
            lines[0].message.clone(),
            lines[0].level,
            lines[0].tag.clone(),
            lines[0].data.clone()
        ),
        (
            "checkout".to_string(),
            TraceLevel::Error,
            Some("pay".to_string()),
            Some(serde_json::json!({ "step": 2 }))
        )
    );
    assert!(lines[1..].iter().all(|l| l.message == "plain"));
}

#[tokio::test]
async fn excluded_host_is_tunnelled_untouched() {
    let origin = spawn_origin("TLS", true).await;
    let h = start(
        Settings {
            ssl_exclude: vec!["localhost".into()],
            ..Settings::default()
        },
        Rules::default(),
    )
    .await;

    // This client trusts only the origin's own certificate, so the request can succeed
    // only if the proxy did not put itself in the middle.
    let origin_cert =
        reqwest::Certificate::from_pem(origin.cert_pem.as_ref().unwrap().as_bytes()).unwrap();
    let client = h
        .client_builder()
        .tls_built_in_root_certs(false)
        .add_root_certificate(origin_cert)
        .build()
        .unwrap();
    let echoed: Value = client
        .get(format!("https://localhost:{}/pinned", origin.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "TLS");

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.method, "CONNECT");
    assert_eq!(flow.host, format!("localhost:{}", origin.port()));
}

// ---------------------------------------------------------------- mocks

#[tokio::test]
async fn mock_serves_an_http_message_file() {
    let origin = spawn_origin("A", false).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mock.http");
    std::fs::write(&file, "HTTP/1.1 418 I'm a teapot\ncontent-type: application/json\nx-mock: yes\n\n{\"mocked\": true}\n").unwrap();

    let h = start(Settings::default(), Rules::default()).await;
    let rule = mock_file(
        format!("http://127.0.0.1:{}/v1/application/info*", origin.port()),
        &file,
        0,
    );
    h.engine
        .apply_rules(Rules {
            mocks: vec![rule],
            ..Rules::default()
        })
        .await;

    let client = h.client();
    let response = client
        .post(format!(
            "http://127.0.0.1:{}/v1/application/info?build=3204",
            origin.port()
        ))
        .body("ping")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 418);
    assert_eq!(response.headers()["x-mock"], "yes");
    assert_eq!(response.text().await.unwrap(), "{\"mocked\": true}\n");
    assert_eq!(
        origin.hits(),
        0,
        "a mapped request must not reach the server"
    );

    // A URL the rule does not cover still goes to the origin.
    let other: Value = client
        .get(format!("http://127.0.0.1:{}/v1/other", origin.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(other["server"], "A");
    assert_eq!(origin.hits(), 1);

    let flows = h.flows(2).await;
    let mocked = &flows[0];
    assert_eq!(mocked.tags, vec![FlowTag::Mock]);
    assert_eq!(mocked.rule_ids, ["local"]);
    assert_eq!(mocked.status, Some(418));
    assert_eq!(mocked.request_size, 4);
    let detail = h.engine.store().detail(mocked.id).unwrap();
    assert_eq!(detail.status_text.as_deref(), Some("I'm a teapot"));
    assert_eq!(detail.request_body.unwrap().text.as_deref(), Some("ping"));
    assert_eq!(
        detail.response_body.unwrap().text.as_deref(),
        Some("{\"mocked\": true}\n")
    );
    assert!(flows[1].tags.is_empty() && flows[1].rule_ids.is_empty());
}

#[tokio::test]
async fn mock_applies_the_configured_delay() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("slow.json");
    std::fs::write(&file, "{}").unwrap();
    let h = start(
        Settings::default(),
        Rules {
            mocks: vec![mock_file("http://slow.test/*".into(), &file, 300)],
            ..Rules::default()
        },
    )
    .await;

    let started = Instant::now();
    let response = h
        .client()
        .get("http://slow.test/thing")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers()["content-type"],
        "application/json; charset=utf-8"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "took {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn mock_serves_files_from_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("js")).unwrap();
    std::fs::write(dir.path().join("js/app.js"), "console.log('local')").unwrap();
    let rule = MockRule {
        id: "dir".into(),
        name: "dir".into(),
        enabled: true,
        matcher: wildcard("http://cdn.test/assets/*".into()),
        delay_ms: 0,
        target: MockTarget::Directory {
            path: dir.path().to_string_lossy().into_owned(),
        },
    };
    let h = start(
        Settings::default(),
        Rules {
            mocks: vec![rule],
            ..Rules::default()
        },
    )
    .await;
    let client = h.client();

    let found = client
        .get("http://cdn.test/assets/js/app.js?v=3")
        .send()
        .await
        .unwrap();
    assert_eq!(found.status(), 200);
    assert_eq!(
        found.headers()["content-type"],
        "application/javascript; charset=utf-8"
    );
    assert_eq!(found.text().await.unwrap(), "console.log('local')");

    let missing = client
        .get("http://cdn.test/assets/js/nope.js")
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
}

#[tokio::test]
async fn disabling_a_rule_takes_effect_without_restart() {
    let origin = spawn_origin("A", false).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mock.json");
    std::fs::write(&file, r#"{"server":"mock"}"#).unwrap();
    let rule = mock_file(format!("http://127.0.0.1:{}/*", origin.port()), &file, 0);
    let h = start(
        Settings::default(),
        Rules {
            mocks: vec![rule.clone()],
            ..Rules::default()
        },
    )
    .await;
    let client = h.client();
    let url = format!("http://127.0.0.1:{}/x", origin.port());

    let first: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(first["server"], "mock");

    h.engine
        .apply_rules(Rules {
            mocks: vec![MockRule {
                enabled: false,
                ..rule
            }],
            ..Rules::default()
        })
        .await;
    let second: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(second["server"], "A");
}

// ---------------------------------------------------------------- redirects

#[tokio::test]
async fn redirect_sends_the_request_to_another_server() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let rule = RedirectRule {
        id: "remote".into(),
        name: "remote".into(),
        enabled: true,
        matcher: wildcard(format!("http://127.0.0.1:{}/api/*", a.port())),
        to_host: "localhost".into(),
        to_port: Some(b.port()),
        ..RedirectRule::default()
    };
    let h = start(
        Settings::default(),
        Rules {
            redirects: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    let url = format!("http://127.0.0.1:{}/api/users?page=2", a.port());
    let echoed: Value = h
        .client()
        .get(&url)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "B");
    assert_eq!(echoed["path"], "/api/users");
    assert_eq!(echoed["query"], "page=2");
    assert_eq!(
        echoed["host"],
        format!("localhost:{}", b.port()),
        "Host follows the new destination by default"
    );
    assert_eq!(a.hits(), 0);

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.url, url, "the list shows the URL the client asked for");
    assert_eq!(flow.tags, vec![FlowTag::Redirect]);
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(
        detail.upstream_url.unwrap(),
        format!("http://localhost:{}/api/users?page=2", b.port())
    );
}

#[tokio::test]
async fn redirect_can_preserve_the_host_header_and_change_the_path() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let rule = RedirectRule {
        id: "remote".into(),
        name: "remote".into(),
        enabled: true,
        matcher: wildcard(format!("http://127.0.0.1:{}/old", a.port())),
        to_host: "localhost".into(),
        to_port: Some(b.port()),
        to_path: "/new/place".into(),
        preserve_host: true,
        ..RedirectRule::default()
    };
    let h = start(
        Settings::default(),
        Rules {
            redirects: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = h
        .client()
        .get(format!("http://127.0.0.1:{}/old", a.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "B");
    assert_eq!(echoed["path"], "/new/place");
    assert_eq!(echoed["host"], format!("127.0.0.1:{}", a.port()));
}

#[tokio::test]
async fn redirect_moves_a_path_and_keeps_what_follows_it() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let rule = RedirectRule {
        id: "remote".into(),
        name: "remote".into(),
        enabled: true,
        matcher: wildcard(format!("http://127.0.0.1:{}/discovery/api/*", a.port())),
        to_host: "localhost".into(),
        to_port: Some(b.port()),
        to_path: "/api/".into(),
        ..RedirectRule::default()
    };
    let h = start(
        Settings::default(),
        Rules {
            redirects: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    let url = format!(
        "http://127.0.0.1:{}/discovery/api/v1/category-container/11612?brands%5B0%5D=51812&page=1",
        a.port()
    );
    let echoed: Value = h
        .client()
        .get(&url)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "B");
    assert_eq!(echoed["path"], "/api/v1/category-container/11612");
    assert_eq!(echoed["query"], "brands%5B0%5D=51812&page=1");
}

/// An Android emulator calls the Mac `10.0.2.2`, an address that means nothing on the Mac
/// itself. A rule that sends it to loopback has to carry the dev server's sockets too.
#[tokio::test]
async fn redirect_also_moves_a_websocket() {
    use futures::{SinkExt, StreamExt};
    use hudsucker::tokio_tungstenite::tungstenite::handshake::server::{
        Request as WsRequest, Response as WsResponse,
    };
    use hudsucker::tokio_tungstenite::tungstenite::protocol::Role;
    use hudsucker::tokio_tungstenite::tungstenite::Message;
    use hudsucker::tokio_tungstenite::{accept_hdr_async, WebSocketStream};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // A WebSocket server that reports the handshake it got and echoes every message.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_port = listener.local_addr().unwrap().port();
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<(String, String)>();
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut seen_tx = Some(seen_tx);
        // The Err type is fixed by tungstenite's handshake `Callback` trait.
        #[allow(clippy::result_large_err)]
        let callback = |req: &WsRequest, response: WsResponse| {
            let host = req
                .headers()
                .get("host")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let _ = seen_tx.take().unwrap().send((req.uri().to_string(), host));
            Ok(response)
        };
        let mut socket = accept_hdr_async(stream, callback).await.unwrap();
        while let Some(Ok(message)) = socket.next().await {
            if message.is_text() && socket.send(message).await.is_err() {
                break;
            }
        }
    });

    let rule = RedirectRule {
        id: "metro".into(),
        name: "metro".into(),
        enabled: true,
        matcher: Matcher {
            url: "http://10.0.2.2:9091/*".into(),
            method: "ANY".into(),
            mode: MatchMode::Wildcard,
            include_subpaths: true,
        },
        to_host: "127.0.0.1".into(),
        to_port: Some(server_port),
        preserve_host: true,
        ..RedirectRule::default()
    };
    let h = start(
        Settings::default(),
        Rules {
            redirects: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    // The handshake as a client sends it to a proxy: with the full URL on the request line.
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", h.port))
        .await
        .unwrap();
    let handshake = "GET http://10.0.2.2:9091/hot?platform=android HTTP/1.1\r\nHost: 10.0.2.2:9091\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    stream.write_all(handshake.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    assert!(
        head.starts_with(b"HTTP/1.1 101"),
        "{}",
        String::from_utf8_lossy(&head)
    );

    let mut socket = WebSocketStream::from_raw_socket(stream, Role::Client, None).await;
    socket.send(Message::text("ping")).await.unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("the socket reaches the mapped server")
        .unwrap()
        .unwrap();
    assert_eq!(reply.into_text().unwrap().as_str(), "ping");

    let (path, host) = seen_rx.await.unwrap();
    assert_eq!(path, "/hot?platform=android");
    assert_eq!(host, "10.0.2.2:9091", "the rule keeps the Host header");

    let flow = &h.flows(1).await[0];
    assert!(flow.is_websocket);
    assert_eq!(
        flow.url, "http://10.0.2.2:9091/hot?platform=android",
        "the list shows the URL the client asked for"
    );
    assert_eq!(flow.tags, vec![FlowTag::Redirect]);
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(
        detail.upstream_url.unwrap(),
        format!("http://127.0.0.1:{server_port}/hot?platform=android")
    );
}

// ---------------------------------------------------------------- exposed ports

#[tokio::test]
async fn exposed_port_forwards_a_local_port() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![exposed_port(local, &origin, false)],
            ..Rules::default()
        },
    )
    .await;
    let status = h.engine.status().await;
    assert_eq!(status.exposed_listeners.len(), 1);
    assert!(
        status.exposed_listeners[0].error.is_none(),
        "{:?}",
        status.exposed_listeners[0].error
    );

    // No proxy configured on the client: it simply talks to the local port.
    let url = format!("http://127.0.0.1:{local}/v1/discovery/home?lang=fa");
    let echoed: Value = direct_client()
        .post(&url)
        .body("payload")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "A");
    assert_eq!(echoed["path"], "/v1/discovery/home");
    assert_eq!(echoed["query"], "lang=fa");
    assert_eq!(echoed["body"], "payload");
    assert_eq!(
        echoed["host"],
        format!("127.0.0.1:{}", origin.port()),
        "Host is rewritten to the remote server"
    );

    // The list shows the real server; the local URL the client used is kept in the detail.
    let remote_url = format!(
        "http://127.0.0.1:{}/v1/discovery/home?lang=fa",
        origin.port()
    );
    let flow = &h.flows(1).await[0];
    assert_eq!(flow.url, remote_url);
    assert_eq!(flow.host, format!("127.0.0.1:{}", origin.port()));
    assert_eq!(flow.path, "/v1/discovery/home?lang=fa");
    assert_eq!(flow.source, FlowSource::Exposed);
    assert_eq!(flow.tags, vec![FlowTag::Expose]);
    assert_eq!(flow.status, Some(200));
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(detail.requested_url.as_deref(), Some(url.as_str()));
    assert!(
        detail.upstream_url.is_none(),
        "nothing redirected the request beyond the rule's own remote"
    );
    assert_eq!(
        detail.request_body.unwrap().text.as_deref(),
        Some("payload")
    );
}

#[tokio::test]
async fn exposed_port_can_preserve_the_host_header() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![exposed_port(local, &origin, true)],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/x"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["host"], format!("127.0.0.1:{local}"));
    drop(h);
}

#[tokio::test]
async fn exposed_port_uses_tls_when_forced() {
    let origin = spawn_origin("TLS", true).await;
    let local = free_port().await;
    let rule = ExposedPort {
        remote_host: "localhost".into(),
        force_ssl: true,
        ..exposed_port(local, &origin, false)
    };
    let h = start(
        Settings {
            ignore_upstream_cert_errors: true,
            ..Settings::default()
        },
        Rules {
            exposed_ports: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/tls"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "TLS");
    let flow = &h.flows(1).await[0];
    assert_eq!(flow.url, format!("https://localhost:{}/tls", origin.port()));
    assert_eq!(flow.scheme, "https");
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(
        detail.requested_url.unwrap(),
        format!("http://127.0.0.1:{local}/tls")
    );
}

#[tokio::test]
async fn mock_applies_to_requests_on_an_exposed_port() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mock.json");
    std::fs::write(&file, r#"{"server":"mock"}"#).unwrap();
    let rules = Rules {
        // Written against the URL shown in the list (the local port).
        mocks: vec![mock_file(
            format!("http://127.0.0.1:{local}/mocked"),
            &file,
            0,
        )],
        exposed_ports: vec![exposed_port(local, &origin, false)],
        ..Rules::default()
    };
    let h = start(Settings::default(), rules).await;

    let mocked: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/mocked"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mocked["server"], "mock");
    assert_eq!(origin.hits(), 0);
    assert_eq!(
        h.flows(1).await[0].tags,
        vec![FlowTag::Expose, FlowTag::Mock]
    );
}

#[tokio::test]
async fn exposed_listeners_follow_rule_changes_and_report_busy_ports() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(Settings::default(), Rules::default()).await;
    let url = format!("http://127.0.0.1:{local}/x");
    assert!(
        direct_client().get(&url).send().await.is_err(),
        "nothing listens before the rule exists"
    );

    h.engine
        .apply_rules(Rules {
            exposed_ports: vec![exposed_port(local, &origin, false)],
            ..Rules::default()
        })
        .await;
    assert_eq!(
        direct_client().get(&url).send().await.unwrap().status(),
        200
    );

    // Turning the tool off closes the port.
    h.engine
        .apply_rules(Rules {
            exposed_ports_enabled: false,
            exposed_ports: vec![exposed_port(local, &origin, false)],
            ..Rules::default()
        })
        .await;
    assert!(direct_client().get(&url).send().await.is_err());
    assert!(h.engine.status().await.exposed_listeners.is_empty());

    // A port somebody else holds is reported, not fatal.
    let busy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let busy_port = busy.local_addr().unwrap().port();
    let status = h
        .engine
        .apply_rules(Rules {
            exposed_ports: vec![exposed_port(busy_port, &origin, false)],
            ..Rules::default()
        })
        .await;
    assert_eq!(
        status.exposed_listeners[0].error.as_deref(),
        Some(format!("Port {busy_port} is already in use").as_str())
    );
    assert!(status.running);
}

#[tokio::test]
async fn misspelt_remote_host_is_flagged_before_and_explained_after() {
    let local = free_port().await;
    // ".invalid" is reserved and never resolves.
    let rule = ExposedPort {
        id: "typo".into(),
        name: "typo".into(),
        enabled: true,
        local_port: local,
        remote_host: "no-such-host.invalid".into(),
        remote_port: 443,
        // A misspelt extra target is reported too; a good one is not.
        targets: vec![
            ExposedTarget {
                name: "x".into(),
                host: "also-missing.invalid".into(),
                port: 443,
            },
            ExposedTarget {
                name: "ok".into(),
                host: "127.0.0.1".into(),
                port: 80,
            },
        ],
        ..ExposedPort::default()
    };
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    // The port is served, and the status already says the host is wrong.
    let listener = &h.engine.status().await.exposed_listeners[0];
    assert!(listener.error.is_none());
    assert_eq!(
        listener.warning.as_deref(),
        Some("Host not found: no-such-host.invalid, also-missing.invalid")
    );

    let response = direct_client()
        .get(format!("http://127.0.0.1:{local}/x"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 502);
    let text = response.text().await.unwrap();
    assert!(
        text.contains("Server not found: \"no-such-host.invalid\" does not resolve"),
        "{text}"
    );
    assert!(h.flows(1).await[0]
        .error
        .as_deref()
        .unwrap()
        .contains("typos"));
}

#[tokio::test]
async fn reachable_remote_host_has_no_warning() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![exposed_port(local, &origin, false)],
            ..Rules::default()
        },
    )
    .await;
    assert!(h.engine.status().await.exposed_listeners[0]
        .warning
        .is_none());
}

#[tokio::test]
async fn exposed_port_is_reachable_on_every_interface_when_lan_is_allowed() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings {
        port: free_port().await,
        allow_lan: true,
        ..Settings::default()
    };
    let engine = Engine::new(
        dir.path(),
        settings,
        Rules {
            exposed_ports: vec![exposed_port(local, &origin, false)],
            ..Rules::default()
        },
    )
    .unwrap();
    let status = engine.start().await;

    // With a network connection the first address is the LAN one; offline only loopback is listed.
    for address in &status.addresses {
        let echoed: Value = direct_client()
            .get(format!("http://{address}:{local}/lan"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(echoed["path"], "/lan", "via {address}");
    }
    assert_eq!(
        status.addresses.last().map(String::as_str),
        Some("127.0.0.1")
    );
}

#[tokio::test]
async fn one_port_serves_several_servers_selected_by_header() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let local = free_port().await;
    let rule = ExposedPort {
        // The echo origin reports x-test back, which lets the test see whether it was forwarded.
        target_header: "x-test".into(),
        // "localhost" and "127.0.0.1" are different names for the test origins.
        targets: vec![ExposedTarget {
            name: "second".into(),
            host: "localhost".into(),
            port: b.port(),
        }],
        ..exposed_port(local, &a, false)
    };
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![rule],
            ..Rules::default()
        },
    )
    .await;
    let url = format!("http://127.0.0.1:{local}/who");
    let client = direct_client();

    // No header: the default server.
    let default: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(default["server"], "A");

    // Header value picks the other one, by name or by host, and is not passed on.
    let by_name: Value = client
        .get(&url)
        .header("x-test", "second")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(by_name["server"], "B");
    assert_eq!(by_name["host"], format!("localhost:{}", b.port()));
    assert_eq!(
        by_name["xTest"], "",
        "the selector header is for the proxy only"
    );
    let by_host: Value = client
        .get(&url)
        .header("x-test", "LOCALHOST")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(by_host["server"], "B");

    // An unknown value is refused rather than sent to the default server.
    let unknown = client
        .get(&url)
        .header("x-test", "third")
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), 400);
    let text = unknown.text().await.unwrap();
    assert!(
        text.contains("No target \"third\"") && text.contains("127.0.0.1, second"),
        "{text}"
    );
    assert_eq!((a.hits(), b.hits()), (1, 2));

    // Each request is listed under the server it actually went to.
    let flows = h.flows(4).await;
    assert_eq!(flows[0].url, format!("http://127.0.0.1:{}/who", a.port()));
    assert_eq!(flows[1].url, format!("http://localhost:{}/who", b.port()));
    assert_eq!(flows[3].state, FlowState::Failed);
    assert!(flows[3]
        .error
        .as_deref()
        .unwrap()
        .starts_with("No target \"third\""));
}

#[tokio::test]
async fn the_default_selector_header_picks_a_server_and_is_not_passed_on() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let local = free_port().await;
    let rule = ExposedPort {
        targets: vec![ExposedTarget {
            name: "second".into(),
            host: "localhost".into(),
            port: b.port(),
        }],
        ..exposed_port(local, &a, false)
    };
    let _h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![rule],
            ..Rules::default()
        },
    )
    .await;
    let url = format!("http://127.0.0.1:{local}/who");
    let client = direct_client();
    let send = |headers: &[(&str, &str)]| {
        let mut request = client.get(&url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.send()
    };

    let picked: Value = send(&[("x-proxyboy-target", "second")])
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (
            picked["server"].as_str(),
            picked["xProxyboyTarget"].as_str()
        ),
        (Some("B"), Some("")),
        "picked, and not passed on"
    );

    // An unknown value is refused, and the answer names the header.
    let unknown = send(&[("x-proxyboy-target", "third")]).await.unwrap();
    assert_eq!(unknown.status(), 400);
    let text = unknown.text().await.unwrap();
    assert!(
        text.contains("The X-Proxyboy-Target header accepts: 127.0.0.1, second"),
        "{text}"
    );
}

#[tokio::test]
async fn a_rule_with_its_own_header_does_not_take_the_default_name() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let local = free_port().await;
    let rule = ExposedPort {
        target_header: "X-Backend".into(),
        targets: vec![ExposedTarget {
            name: "second".into(),
            host: "localhost".into(),
            port: b.port(),
        }],
        ..exposed_port(local, &a, false)
    };
    let _h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    // To this rule X-Proxyboy-Target is an ordinary header of the app's: it picks nothing and is passed on.
    let echoed: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/who"))
        .header("x-proxyboy-target", "second")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (
            echoed["server"].as_str(),
            echoed["xProxyboyTarget"].as_str()
        ),
        (Some("A"), Some("second"))
    );
}

#[tokio::test]
async fn redirect_on_an_exposed_port_reports_all_three_urls() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let local = free_port().await;
    let redirect = RedirectRule {
        id: "remote".into(),
        name: "remote".into(),
        enabled: true,
        // Written against the remote URL, which is what the list shows.
        matcher: wildcard(format!("http://127.0.0.1:{}/*", a.port())),
        to_host: "localhost".into(),
        to_port: Some(b.port()),
        ..RedirectRule::default()
    };
    let h = start(
        Settings::default(),
        Rules {
            redirects: vec![redirect],
            exposed_ports: vec![exposed_port(local, &a, false)],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/x"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "B");

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.url, format!("http://127.0.0.1:{}/x", a.port()));
    assert_eq!(flow.tags, vec![FlowTag::Expose, FlowTag::Redirect]);
    assert_eq!(
        flow.rule_ids,
        ["rev", "remote"],
        "one rule per tag, in the same order"
    );
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(
        detail.requested_url.unwrap(),
        format!("http://127.0.0.1:{local}/x")
    );
    assert_eq!(
        detail.upstream_url.unwrap(),
        format!("http://localhost:{}/x", b.port())
    );
}

// ---------------------------------------------------------------- any-domain exposed port

fn any_domain_rule(local_port: u16) -> ExposedPort {
    ExposedPort {
        id: "any".into(),
        name: "any".into(),
        enabled: true,
        local_port,
        any_domain: true,
        ..ExposedPort::default()
    }
}

#[tokio::test]
async fn any_domain_port_forwards_by_path_prefix() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;

    // The rule names no server of its own, and still listens without complaint.
    let listener = &h.engine.status().await.exposed_listeners[0];
    assert!(
        listener.error.is_none() && listener.warning.is_none(),
        "{listener:?}"
    );

    let client = direct_client();
    let first = format!(
        "http://127.0.0.1:{local}/127.0.0.1:{}/v1/users?page=2",
        a.port()
    );
    let echoed: Value = client
        .post(&first)
        .body("payload")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "A");
    assert_eq!(
        echoed["path"], "/v1/users",
        "the server gets its own path, without the prefix"
    );
    assert_eq!(echoed["query"], "page=2");
    assert_eq!(echoed["body"], "payload");
    assert_eq!(echoed["host"], format!("127.0.0.1:{}", a.port()));

    let second = format!("http://127.0.0.1:{local}/http://localhost:{}/who", b.port());
    let echoed: Value = client
        .get(&second)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "B");
    assert_eq!(echoed["path"], "/who");
    assert_eq!(echoed["host"], format!("localhost:{}", b.port()));

    // Each request is listed under the real server; the address the client used is kept.
    let flows = h.flows(2).await;
    assert_eq!(
        flows[0].url,
        format!("http://127.0.0.1:{}/v1/users?page=2", a.port())
    );
    assert_eq!(flows[1].url, format!("http://localhost:{}/who", b.port()));
    assert_eq!(flows[0].source, FlowSource::Exposed);
    assert_eq!(flows[0].tags, vec![FlowTag::Expose]);
    let detail = h.engine.store().detail(flows[0].id).unwrap();
    assert_eq!(detail.requested_url.as_deref(), Some(first.as_str()));
    assert!(detail.upstream_url.is_none());
}

#[tokio::test]
async fn any_domain_port_reaches_tls_servers() {
    let origin = spawn_origin("TLS", true).await;
    let local = free_port().await;
    let h = start(
        Settings {
            ignore_upstream_cert_errors: true,
            ..Settings::default()
        },
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;

    let url = format!(
        "http://127.0.0.1:{local}/https://localhost:{}/x",
        origin.port()
    );
    let echoed: Value = direct_client()
        .get(&url)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "TLS");
    assert_eq!(
        h.flows(1).await[0].url,
        format!("https://localhost:{}/x", origin.port())
    );
}

#[tokio::test]
async fn a_path_without_a_server_is_explained() {
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;
    let client = direct_client();

    let url = format!("http://127.0.0.1:{local}/v1/users");
    let refused = client.get(&url).send().await.unwrap();
    assert_eq!(refused.status(), 400);
    let text = refused.text().await.unwrap();
    assert!(
        text.contains("takes the server from the start of the path")
            && text.contains("/https://api.example.com/v1/users"),
        "{text}"
    );

    // A request that names the port itself would never end.
    let circle = client
        .get(format!("http://127.0.0.1:{local}/127.0.0.1:{local}/x"))
        .send()
        .await
        .unwrap();
    assert_eq!(circle.status(), 400);
    assert!(circle.text().await.unwrap().contains("round in a circle"));

    // Both show up in the list, so the mistake can be seen from the Mac.
    let flows = h.flows(2).await;
    assert_eq!(flows[0].url, url);
    assert_eq!(flows[0].state, FlowState::Failed);
    assert_eq!(flows[1].state, FlowState::Failed);
}

#[tokio::test]
async fn the_header_names_the_server_on_an_any_domain_port() {
    let a = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/who"))
        .header("x-proxyboy-target", format!("127.0.0.1:{}", a.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "A");
    assert_eq!(
        echoed["path"], "/who",
        "with the header, the whole path is the server's"
    );
    assert_eq!(echoed["xProxyboyTarget"], "");
    drop(h);
}

#[tokio::test]
async fn redirects_and_cookies_come_back_through_the_port() {
    let a = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;
    let prefix = format!("/127.0.0.1:{}", a.port());
    let url = format!("http://127.0.0.1:{local}{prefix}/redirect");

    let patient = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let response = patient.get(&url).send().await.unwrap();
    assert_eq!(response.status(), 302);
    assert_eq!(
        response.headers()["location"],
        format!("{prefix}/landed?from=redirect")
    );
    let cookies: Vec<&str> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(
        cookies,
        [
            format!("session=abc; Path={prefix}/; HttpOnly"),
            "theme=dark".to_string()
        ]
    );

    // The capture still shows what the server itself sent.
    let flow = &h.flows(1).await[0];
    let detail = h.engine.store().detail(flow.id).unwrap();
    let sent = |name: &str| {
        detail
            .response_headers
            .iter()
            .filter(|h| h.name == name)
            .map(|h| h.value.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(sent("location"), ["/landed?from=redirect"]);
    assert_eq!(
        sent("set-cookie")[0],
        "session=abc; Path=/; Domain=example.com; Secure; HttpOnly"
    );

    // A client that follows the redirect stays on the port and reaches the same server.
    let landed: Value = direct_client()
        .get(&url)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (
            landed["server"].as_str(),
            landed["path"].as_str(),
            landed["query"].as_str()
        ),
        (Some("A"), Some("/landed"), Some("from=redirect"))
    );
}

#[tokio::test]
async fn mock_folder_rule_uses_the_servers_own_path() {
    let a = spawn_origin("A", false).await;
    let local = free_port().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("js")).unwrap();
    std::fs::write(dir.path().join("js/app.js"), "console.log('local')").unwrap();
    let rule = MockRule {
        id: "dir".into(),
        name: "dir".into(),
        enabled: true,
        // Written against the real server, the way the list shows the request.
        matcher: wildcard(format!("http://127.0.0.1:{}/assets/*", a.port())),
        delay_ms: 0,
        target: MockTarget::Directory {
            path: dir.path().to_string_lossy().into_owned(),
        },
    };
    let h = start(
        Settings::default(),
        Rules {
            mocks: vec![rule],
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;

    let found = direct_client()
        .get(format!(
            "http://127.0.0.1:{local}/127.0.0.1:{}/assets/js/app.js",
            a.port()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(found.status(), 200);
    assert_eq!(found.text().await.unwrap(), "console.log('local')");
    assert_eq!(a.hits(), 0);
    assert_eq!(
        h.flows(1).await[0].tags,
        vec![FlowTag::Expose, FlowTag::Mock]
    );
}

#[tokio::test]
async fn trace_lines_and_pairing_are_served_under_proxyboy_gate() {
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;
    let client = direct_client();
    let base = format!("http://127.0.0.1:{local}/proxyboy.gate");

    // An app that only knows this one address can still send its trace lines.
    let reply: Value = client
        .post(format!("{base}/trace?tag=cart"))
        .body("cart loaded")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply["stored"], true);
    assert_eq!(h.engine.store().trace_lines()[0].message, "cart loaded");

    // The landing page links to the certificate where it really is on this port.
    let landing = client
        .get(format!("{base}/"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(landing.contains("href=\"/proxyboy.gate/ssl\""), "{landing}");
    let certificate = client
        .get(format!("{base}/ssl"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(certificate.starts_with("-----BEGIN CERTIFICATE-----"));

    // Pairing answers with the address to use, and only to the right token.
    let token = h.engine.devices().snapshot().token;
    let paired = client
        .get(format!("{base}/pair?token={token}&name=Test%20phone"))
        .send()
        .await
        .unwrap();
    assert_eq!(paired.headers()["cache-control"], "no-store");
    let paired: Value = paired.json().await.unwrap();
    assert_eq!(
        paired,
        serde_json::json!({ "ok": true, "endpoint": format!("http://127.0.0.1:{local}"), "device": "127.0.0.1", "name": "Test phone" })
    );
    let refused = client
        .get(format!("{base}/pair?token=wrong"))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 403);
    assert_eq!(refused.json::<Value>().await.unwrap()["ok"], false);
    // A phone's camera opens the address in a browser, which gets a page to read.
    let page = client
        .get(format!("{base}/pair?token={token}"))
        .header("accept", "text/html,*/*")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("This device is paired"), "{page}");

    assert!(
        h.engine.store().is_empty(),
        "none of this is captured as a request"
    );
}

#[tokio::test]
async fn a_paired_only_port_lets_this_mac_through() {
    // Other addresses cannot be tried over loopback; the pipeline's own tests cover them.
    let a = spawn_origin("A", false).await;
    let local = free_port().await;
    let rule = ExposedPort {
        paired_only: true,
        ..exposed_port(local, &a, false)
    };
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = direct_client()
        .get(format!("http://127.0.0.1:{local}/x"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "A");
    // A one-server rule that asks for pairing serves the pair page too.
    let token = h.engine.devices().snapshot().token;
    let paired: Value = direct_client()
        .get(format!(
            "http://127.0.0.1:{local}/proxyboy.gate/pair?token={token}"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(paired["ok"], true);
}

#[tokio::test]
async fn the_proxyboy_gate_prefix_serves_trace_lines_pairing_and_the_certificate() {
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![any_domain_rule(local)],
            ..Rules::default()
        },
    )
    .await;
    let client = direct_client();
    let base = format!("http://127.0.0.1:{local}/proxyboy.gate");

    let reply: Value = client
        .post(format!("{base}/trace?tag=cart"))
        .body("cart loaded")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply, serde_json::json!({ "stored": true, "id": 1 }));
    assert_eq!(
        h.engine.store().trace_lines()[0].tag.as_deref(),
        Some("cart")
    );

    for page in ["/ssl", "/proxyboy-ca.pem"] {
        let certificate = client
            .get(format!("{base}{page}"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(&certificate, &h.engine.ca().cert_pem, "{page}");
    }
    // The landing page points to the certificate under the same prefix.
    let landing = client
        .get(format!("{base}/"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(landing.contains("href=\"/proxyboy.gate/ssl\""), "{landing}");

    let token = h.engine.devices().snapshot().token;
    let paired: Value = client
        .get(format!("{base}/pair?token={token}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(paired["ok"], true);
    assert!(
        h.engine.store().is_empty(),
        "none of this is captured as a request"
    );
}

// ---------------------------------------------------------------- scripts

fn script_rule(url: String, code: &str) -> ScriptRule {
    ScriptRule {
        id: "script".into(),
        name: "Test script".into(),
        enabled: true,
        matcher: wildcard(url),
        run_on_request: true,
        run_on_response: true,
        answer_without_server: false,
        code: code.into(),
    }
}

fn scripts(rule: ScriptRule) -> Rules {
    Rules {
        scripts: vec![rule],
        ..Rules::default()
    }
}

#[tokio::test]
async fn script_changes_the_request_before_it_is_sent() {
    let origin = spawn_origin("A", false).await;
    let code = r#"
        async function onRequest(context, url, request) {
          console.log("request to", url);
          request.headers["X-Test"] = "from-script";
          request.queries.added = "1";
          request.body = { wrapped: request.body };
          return request;
        }"#;
    let rule = ScriptRule {
        run_on_response: false,
        ..script_rule(format!("http://127.0.0.1:{}/api/*", origin.port()), code)
    };
    let h = start(Settings::default(), scripts(rule)).await;

    let url = format!("http://127.0.0.1:{}/api/items?page=2", origin.port());
    let echoed: Value = h
        .client()
        .post(&url)
        .header("content-type", "application/json")
        .body(r#"{"a":1}"#)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["xTest"], "from-script");
    assert_eq!(echoed["query"], "page=2&added=1");
    assert_eq!(echoed["body"], r#"{"wrapped":{"a":1}}"#);

    // The flow shows the request as it was sent, and is marked as scripted.
    let flow = &h.flows(1).await[0];
    assert_eq!(flow.tags, vec![FlowTag::Script]);
    assert_eq!(flow.rule_ids, ["script"]);
    assert_eq!(flow.url, url, "the list keeps the URL the client asked for");
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert!(detail
        .request_headers
        .iter()
        .any(|h| h.name == "x-test" && h.value == "from-script"));
    assert_eq!(
        detail.request_body.unwrap().text.as_deref(),
        Some(r#"{"wrapped":{"a":1}}"#)
    );
    assert_eq!(
        detail.upstream_url.unwrap(),
        format!(
            "http://127.0.0.1:{}/api/items?page=2&added=1",
            origin.port()
        )
    );

    let logs = h.engine.script_logs(0);
    assert_eq!(logs.len(), 1);
    assert_eq!(
        (logs[0].level.as_str(), logs[0].message.as_str()),
        ("log", format!("request to {url}").as_str())
    );
    assert_eq!(logs[0].rule_name, "Test script");

    // A URL the rule does not match is left alone.
    let other: Value = h
        .client()
        .get(format!("http://127.0.0.1:{}/other", origin.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(other["xTest"], "");
}

#[tokio::test]
async fn script_changes_the_response_including_compressed_bodies() {
    let origin = spawn_origin("A", false).await;
    let code = r#"
        async function onResponse(context, url, request, response) {
          response.statusCode = 201;
          response.headers["X-Scripted"] = "yes";
          response.body.note = request.method + " edited";
          return response;
        }"#;
    let rule = ScriptRule {
        run_on_request: false,
        ..script_rule(format!("http://127.0.0.1:{}/gzip", origin.port()), code)
    };
    let h = start(Settings::default(), scripts(rule)).await;

    // /gzip answers with a gzip-compressed JSON body; the script sees it as an object.
    let response = h
        .client()
        .get(format!("http://127.0.0.1:{}/gzip", origin.port()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(response.headers()["x-scripted"], "yes");
    assert!(
        response.headers().get("content-encoding").is_none(),
        "the edited body is sent uncompressed"
    );
    let body: Value = response.json().await.unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "compressed": true, "note": "GET edited" })
    );

    let flow = &h.flows(1).await[0];
    assert_eq!(flow.status, Some(201));
    let detail = h.engine.store().detail(flow.id).unwrap();
    assert_eq!(
        detail.response_body.unwrap().text.as_deref(),
        Some(r#"{"compressed":true,"note":"GET edited"}"#)
    );
    assert_eq!(detail.status_text.as_deref(), Some("Created"));
}

#[tokio::test]
async fn script_answers_without_contacting_the_server() {
    let origin = spawn_origin("A", false).await;
    let code = r#"
        function onResponse(context, url, request, response) {
          response.statusCode = 418;
          response.headers["Content-Type"] = "application/json";
          response.body = { mocked: true, asked: request.path };
          return response;
        }"#;
    let rule = ScriptRule {
        run_on_request: false,
        run_on_response: false,
        answer_without_server: true,
        ..script_rule(format!("http://127.0.0.1:{}/*", origin.port()), code)
    };
    let h = start(Settings::default(), scripts(rule)).await;

    let response = h
        .client()
        .post(format!("http://127.0.0.1:{}/v1/thing", origin.port()))
        .body("ignored")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 418);
    let body: Value = response.json().await.unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "mocked": true, "asked": "/v1/thing" })
    );
    assert_eq!(origin.hits(), 0);

    let detail = h.engine.store().detail(h.flows(1).await[0].id).unwrap();
    assert_eq!(
        detail.request_body.unwrap().text.as_deref(),
        Some("ignored"),
        "the request body is still captured"
    );
}

#[tokio::test]
async fn failing_script_leaves_traffic_untouched_and_reports_in_the_console() {
    let origin = spawn_origin("A", false).await;
    let code = r#"
        function onRequest(context, url, request) { console.log("before the error"); throw new Error("boom"); }
        function onResponse(context, url, request, response) { response.statusCode = "not a number"; return response; }"#;
    let h = start(
        Settings::default(),
        scripts(script_rule(
            format!("http://127.0.0.1:{}/*", origin.port()),
            code,
        )),
    )
    .await;

    let response = h
        .client()
        .post(format!("http://127.0.0.1:{}/x", origin.port()))
        .body("payload")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let echoed: Value = response.json().await.unwrap();
    assert_eq!(echoed["body"], "payload");
    assert_eq!(echoed["server"], "A");

    let logs = h.engine.script_logs(0);
    let lines: Vec<(&str, &str)> = logs
        .iter()
        .map(|l| (l.level.as_str(), l.message.as_str()))
        .collect();
    assert_eq!(
        lines,
        vec![
            ("log", "before the error"),
            ("error", "Error: boom"),
            ("error", "onResponse returned a response that cannot be sent: statusCode must be a number between 100 and 999"),
        ]
    );
    // "Everything after N" is what the console view asks for.
    assert_eq!(h.engine.script_logs(logs[1].seq).len(), 1);
    h.engine.clear_script_logs();
    assert!(h.engine.script_logs(0).is_empty());
}

#[tokio::test]
async fn script_can_send_the_request_to_another_server() {
    let a = spawn_origin("A", false).await;
    let b = spawn_origin("B", false).await;
    let code = format!("function onRequest(context, url, request) {{ request.host = 'localhost'; request.port = {}; request.path = '/moved'; return request; }}", b.port());
    let rule = ScriptRule {
        run_on_response: false,
        ..script_rule(format!("http://127.0.0.1:{}/*", a.port()), &code)
    };
    let h = start(Settings::default(), scripts(rule)).await;

    let echoed: Value = h
        .client()
        .get(format!("http://127.0.0.1:{}/here", a.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["server"], "B");
    assert_eq!(echoed["path"], "/moved");
    assert_eq!(echoed["host"], format!("localhost:{}", b.port()));
    assert_eq!(a.hits(), 0);
    let detail = h.engine.store().detail(h.flows(1).await[0].id).unwrap();
    assert_eq!(
        detail.upstream_url.unwrap(),
        format!("http://localhost:{}/moved", b.port())
    );
}

#[tokio::test]
async fn shared_state_survives_between_calls_and_body_can_come_from_a_file() {
    let origin = spawn_origin("A", false).await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("canned.txt");
    std::fs::write(&file, "from a file").unwrap();
    let code = format!(
        r#"function onResponse(context, url, request, response) {{
             context.sharedState.calls = (context.sharedState.calls || 0) + 1;
             response.headers["x-calls"] = context.sharedState.calls;
             if (request.path === "/file") response.bodyFilePath = {:?};
             return response;
           }}"#,
        file.to_string_lossy()
    );
    let rule = ScriptRule {
        run_on_request: false,
        ..script_rule(format!("http://127.0.0.1:{}/*", origin.port()), &code)
    };
    let h = start(Settings::default(), scripts(rule)).await;
    let client = h.client();
    let base = format!("http://127.0.0.1:{}", origin.port());

    let first = client.get(format!("{base}/one")).send().await.unwrap();
    assert_eq!(first.headers()["x-calls"], "1");
    // The body was not touched, so the server's bytes pass through as they were.
    let echoed: Value = first.json().await.unwrap();
    assert_eq!(echoed["path"], "/one");

    let second = client.get(format!("{base}/file")).send().await.unwrap();
    assert_eq!(second.headers()["x-calls"], "2");
    assert_eq!(second.text().await.unwrap(), "from a file");
}

#[tokio::test]
async fn disabled_scripts_do_not_run() {
    let origin = spawn_origin("A", false).await;
    let rule = script_rule(
        format!("http://127.0.0.1:{}/*", origin.port()),
        "function onRequest(c, u, request) { request.headers['x-test'] = 'ran'; return request; }",
    );
    let h = start(
        Settings::default(),
        Rules {
            scripts_enabled: false,
            scripts: vec![rule],
            ..Rules::default()
        },
    )
    .await;

    let echoed: Value = h
        .client()
        .get(format!("http://127.0.0.1:{}/x", origin.port()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(echoed["xTest"], "");
    assert!(h.flows(1).await[0].tags.is_empty());
}

#[tokio::test]
async fn exposed_listener_survives_being_restarted_on_the_same_port() {
    let origin = spawn_origin("A", false).await;
    let local = free_port().await;
    let h = start(
        Settings::default(),
        Rules {
            exposed_ports: vec![exposed_port(local, &origin, false)],
            ..Rules::default()
        },
    )
    .await;
    let url = format!("http://127.0.0.1:{local}/x");

    // Editing the rule replaces its listener: the old one must be gone before the new one binds.
    for preserve_host in [true, false, true] {
        let status = h
            .engine
            .apply_rules(Rules {
                exposed_ports: vec![exposed_port(local, &origin, preserve_host)],
                ..Rules::default()
            })
            .await;
        assert_eq!(status.exposed_listeners[0].error, None);
        assert_eq!(
            direct_client().get(&url).send().await.unwrap().status(),
            200
        );
    }
}

// ---------------------------------------------------------------- settings

#[tokio::test]
async fn changing_the_port_moves_the_proxy() {
    let origin = spawn_origin("A", false).await;
    let h = start(Settings::default(), Rules::default()).await;
    let new_port = free_port().await;

    let status = h
        .engine
        .apply_settings(Settings {
            port: new_port,
            allow_lan: false,
            ..Settings::default()
        })
        .await;
    assert!(status.running);
    assert_eq!(status.port, new_port);

    let moved = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{new_port}")).unwrap())
        .build()
        .unwrap();
    assert_eq!(
        moved
            .get(format!("http://127.0.0.1:{}/x", origin.port()))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert!(
        h.client()
            .get(format!("http://127.0.0.1:{}/x", origin.port()))
            .send()
            .await
            .is_err(),
        "the old port is closed"
    );
}

#[tokio::test]
async fn busy_proxy_port_is_reported_in_status() {
    let busy = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = busy.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::new(
        dir.path(),
        Settings {
            port,
            allow_lan: false,
            ..Settings::default()
        },
        Rules::default(),
    )
    .unwrap();

    let status = engine.start().await;
    assert!(!status.running);
    assert_eq!(
        status.error.as_deref(),
        Some(format!("Port {port} is already in use").as_str())
    );
}
