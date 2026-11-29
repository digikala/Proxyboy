//! Tests of the update check and download against an HTTP server on loopback.

use super::*;
use serde_json::json;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::net::TcpListener;

#[derive(Clone)]
struct Answer {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    /// Content-Length to announce when it should differ from the body (a cut-off transfer).
    announced_length: Option<usize>,
    delay: Duration,
    /// Send this many bytes of the body, then go silent with the connection open.
    stall_after: Option<usize>,
}

impl Answer {
    fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type,
            body: body.into(),
            announced_length: None,
            delay: Duration::ZERO,
            stall_after: None,
        }
    }
}

type Routes = Arc<Mutex<HashMap<String, Answer>>>;
type Requests = Arc<Mutex<Vec<String>>>;

/// A tiny HTTP/1.1 server: one request per connection, answers looked up by request target.
struct TestServer {
    addr: SocketAddr,
    routes: Routes,
    /// The head (request line and headers) of every request received.
    requests: Requests,
}

impl TestServer {
    async fn start() -> Self {
        Self::start_with(None).await
    }

    async fn start_with(tls: Option<tokio_rustls::TlsAcceptor>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Self {
            addr: listener.local_addr().unwrap(),
            routes: Routes::default(),
            requests: Requests::default(),
        };
        let (routes, requests) = (Arc::clone(&server.routes), Arc::clone(&server.requests));
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let (routes, requests, tls) =
                    (Arc::clone(&routes), Arc::clone(&requests), tls.clone());
                tokio::spawn(async move {
                    match tls {
                        // A client that rejects the certificate ends the handshake; nothing to answer.
                        Some(acceptor) => {
                            if let Ok(stream) = acceptor.accept(stream).await {
                                answer(stream, routes, requests).await
                            }
                        }
                        None => answer(stream, routes, requests).await,
                    }
                });
            }
        });
        server
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    fn on(&self, path: &str, answer: Answer) {
        self.routes.lock().unwrap().insert(path.to_string(), answer);
    }

    fn json(&self, path: &str, value: Value) {
        self.on(
            path,
            Answer::new(200, "application/json", value.to_string()),
        );
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

async fn answer<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    routes: Routes,
    requests: Requests,
) {
    let mut head = Vec::new();
    let mut buffer = [0u8; 2048];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&buffer[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let target = head
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_string();
    requests.lock().unwrap().push(head);

    let found = routes.lock().unwrap().get(&target).cloned();
    let answer = found.unwrap_or_else(|| Answer::new(404, "text/html", "<h1>Not Found</h1>"));
    tokio::time::sleep(answer.delay).await;
    let length = answer.announced_length.unwrap_or(answer.body.len());
    let head = format!("HTTP/1.1 {} Status\r\ncontent-type: {}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n", answer.status, answer.content_type);
    let _ = stream.write_all(head.as_bytes()).await;
    if let Some(sent) = answer.stall_after {
        let _ = stream.write_all(&answer.body[..sent]).await;
        let _ = stream.flush().await;
        tokio::time::sleep(Duration::from_secs(30)).await;
        return;
    }
    let _ = stream.write_all(&answer.body).await;
    let _ = stream.shutdown().await;
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The release the website would announce: one zip per architecture.
fn release(version: &str) -> Value {
    json!({
        "version": version,
        "publishedAt": "2026-11-23T10:00:00.000Z",
        "changelog": [
            { "version": version, "date": "2026-11-23", "changes": ["Faster search", "Fixes a crash on wake"] },
            { "version": "1.0.0", "date": "2026-11-01", "changes": ["First release"] },
        ],
        "downloads": [
            { "arch": "x64", "url": format!("https://updates.example.com/downloads/Proxyboy-{version}-x64.zip"),
              "fileName": format!("Proxyboy-{version}-x64.zip"), "size": 9000001, "sha256": "aa".repeat(32) },
            { "arch": "arm64", "url": format!("https://updates.example.com/downloads/Proxyboy-{version}-arm64.zip"),
              "fileName": format!("Proxyboy-{version}-arm64.zip"), "size": 8327434, "sha256": "bb".repeat(32) },
        ]
    })
}

/// Names of everything in `dir`, hidden files included.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The smallest thing `download` takes for a zip archive: the right first four bytes.
const ZIP: &[u8] = b"PK\x03\x04 contents";

/// `content` behind a zip archive's first bytes.
fn zip_of(content: &[u8]) -> Vec<u8> {
    [b"PK\x03\x04".as_slice(), content].concat()
}

fn zip_at(url: String, file_name: &str, bytes: &[u8]) -> UpdateDownload {
    UpdateDownload {
        url,
        file_name: file_name.to_string(),
        size: Some(bytes.len() as u64),
        sha256: Some(sha256_hex(bytes)),
    }
}

// ---------------------------------------------------------------- check

#[tokio::test]
async fn a_newer_version_is_available_with_the_download_for_this_architecture() {
    let server = TestServer::start().await;
    server.json("/api/latest", release("1.2.0"));

    let arm = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap();
    assert!(arm.update_available);
    assert_eq!(arm.current_version, "1.1.0");
    assert_eq!(arm.latest_version.as_deref(), Some("1.2.0"));
    assert_eq!(
        arm.published_at.as_deref(),
        Some("2026-11-23T10:00:00.000Z")
    );
    assert_eq!(
        arm.changelog,
        [ChangelogEntry {
            version: "1.2.0".into(),
            date: Some("2026-11-23".into()),
            changes: vec!["Faster search".into(), "Fixes a crash on wake".into()]
        }]
    );
    assert_eq!(arm.arch, "arm64");
    assert_eq!(
        arm.download,
        Some(UpdateDownload {
            url: "https://updates.example.com/downloads/Proxyboy-1.2.0-arm64.zip".into(),
            file_name: "Proxyboy-1.2.0-arm64.zip".into(),
            size: Some(8327434),
            sha256: Some("bb".repeat(32)),
        })
    );

    let intel = check(&server.url("/api/latest"), "1.1.0", "x64")
        .await
        .unwrap();
    assert_eq!(intel.download.unwrap().file_name, "Proxyboy-1.2.0-x64.zip");
}

#[tokio::test]
async fn the_request_goes_to_the_address_exactly_as_configured() {
    let server = TestServer::start().await;
    server.json("/updates/latest.json?channel=beta", release("1.2.0"));

    let result = check(
        &format!("  {}  ", server.url("/updates/latest.json?channel=beta")),
        "1.1.0",
        "arm64",
    )
    .await
    .unwrap();
    assert!(result.update_available);

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let head = requests[0].to_ascii_lowercase();
    assert!(
        head.starts_with("get /updates/latest.json?channel=beta http/1.1\r\n"),
        "{head}"
    );
    assert!(
        head.contains(&format!(
            "user-agent: proxyboy/{}\r\n",
            env!("CARGO_PKG_VERSION")
        )),
        "{head}"
    );
    assert!(head.contains("accept: application/json\r\n"), "{head}");
}

#[tokio::test]
async fn the_same_or_an_older_version_is_not_an_update() {
    let server = TestServer::start().await;
    server.json("/api/latest", release("1.2.0"));

    let same = check(&server.url("/api/latest"), "1.2.0", "arm64")
        .await
        .unwrap();
    assert!(!same.update_available);
    assert_eq!(same.latest_version.as_deref(), Some("1.2.0"));

    let older = check(&server.url("/api/latest"), "2.0.0", "arm64")
        .await
        .unwrap();
    assert!(!older.update_available);
    assert_eq!(older.current_version, "2.0.0");
}

#[tokio::test]
async fn versions_are_compared_as_numbers_not_text() {
    let server = TestServer::start().await;
    server.json("/ten", release("1.10.0"));
    server.json("/nine", release("1.9.0"));

    assert!(
        check(&server.url("/ten"), "1.9.0", "arm64")
            .await
            .unwrap()
            .update_available
    );
    assert!(
        !check(&server.url("/nine"), "1.10.0", "arm64")
            .await
            .unwrap()
            .update_available
    );
    // A pre-release comes before its release.
    assert!(
        check(&server.url("/ten"), "1.10.0-beta.1", "arm64")
            .await
            .unwrap()
            .update_available
    );
}

#[tokio::test]
async fn optional_fields_may_be_missing_and_the_version_may_start_with_v() {
    let server = TestServer::start().await;
    server.json("/api/latest", json!({ "version": "v1.2.0", "downloads": [{ "arch": "arm64", "url": server.url("/files/Proxyboy.zip") }] }));

    let result = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap();
    assert!(result.update_available);
    assert_eq!(result.latest_version.as_deref(), Some("1.2.0"));
    assert_eq!(result.published_at, None);
    assert_eq!(result.changelog, []);
    assert_eq!(
        result.download,
        Some(UpdateDownload {
            url: server.url("/files/Proxyboy.zip"),
            file_name: "Proxyboy.zip".into(),
            size: None,
            sha256: None
        })
    );
}

#[tokio::test]
async fn fields_of_the_wrong_type_count_as_missing() {
    let server = TestServer::start().await;
    server.json(
        "/api/latest",
        json!({ "version": "1.2.0", "publishedAt": 1795428000, "changelog": "none",
                "downloads": [{ "arch": "ARM64", "url": "/get?id=7", "fileName": 7, "size": "big", "sha256": "ABCDEF" }] }),
    );

    let result = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap();
    assert_eq!(result.published_at, None);
    assert_eq!(result.changelog, []);
    let download = result.download.unwrap();
    // The URL carries no usable name, so the file is named after the release.
    assert_eq!(download.file_name, "Proxyboy-1.2.0-arm64.zip");
    assert_eq!(download.size, None);
    assert_eq!(download.sha256.as_deref(), Some("abcdef"));
}

#[tokio::test]
async fn a_file_name_from_the_server_is_used_as_given_even_when_it_is_not_the_app_name() {
    // The website may offer an archive under any name.
    let server = TestServer::start().await;
    server.json("/api/latest", json!({ "version": "1.2.0", "downloads": [{ "arch": "arm64", "url": "/get?id=7", "fileName": "Build-1.2.0-arm64.zip" }] }));

    let download = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap()
        .download
        .unwrap();
    assert_eq!(download.file_name, "Build-1.2.0-arm64.zip");
}

#[tokio::test]
async fn the_change_log_covers_every_version_newer_than_this_one_newest_first() {
    let server = TestServer::start().await;
    server.json(
        "/api/latest",
        json!({ "version": "1.10.0", "changelog": [
            { "version": "1.9.0", "date": "2026-10-01", "changes": ["Nine"] },
            { "version": "1.1.0", "date": "2026-09-01", "changes": ["What this app already has"] },
            { "version": "v1.10.0", "date": "2026-11-23", "changes": ["  Ten  ", "", 7, "Also ten"] },
            { "version": "1.2.0", "changes": "not a list" },
            { "version": "1.0.0", "date": "2026-08-01", "changes": ["First release"] },
            { "version": "soon", "changes": ["Not a version"] },
            { "changes": ["No version"] },
            "not an entry",
        ] }),
    );

    let result = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap();
    assert_eq!(
        result.changelog,
        [
            ChangelogEntry {
                version: "1.10.0".into(),
                date: Some("2026-11-23".into()),
                changes: vec!["Ten".into(), "Also ten".into()]
            },
            ChangelogEntry {
                version: "1.9.0".into(),
                date: Some("2026-10-01".into()),
                changes: vec!["Nine".into()]
            },
            ChangelogEntry {
                version: "1.2.0".into(),
                date: None,
                changes: vec![]
            },
        ]
    );

    // Up to date: nothing is newer, so there is nothing to list.
    assert_eq!(
        check(&server.url("/api/latest"), "1.10.0", "arm64")
            .await
            .unwrap()
            .changelog,
        []
    );
}

#[tokio::test]
async fn a_relative_download_url_is_resolved_against_the_endpoint() {
    let server = TestServer::start().await;
    let with_url =
        |url: &str| json!({ "version": "1.2.0", "downloads": [{ "arch": "arm64", "url": url }] });
    server.json(
        "/api/latest",
        with_url("/downloads/Proxyboy-1.2.0-arm64.zip"),
    );
    server.json("/api/sibling", with_url("files/Proxyboy-1.2.0-arm64.zip"));

    let rooted = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap()
        .download
        .unwrap();
    assert_eq!(
        rooted.url,
        server.url("/downloads/Proxyboy-1.2.0-arm64.zip")
    );
    assert_eq!(rooted.file_name, "Proxyboy-1.2.0-arm64.zip");

    let sibling = check(&server.url("/api/sibling"), "1.1.0", "arm64")
        .await
        .unwrap()
        .download
        .unwrap();
    assert_eq!(
        sibling.url,
        server.url("/api/files/Proxyboy-1.2.0-arm64.zip")
    );
}

#[tokio::test]
async fn a_release_without_a_zip_for_this_architecture_has_no_download() {
    let server = TestServer::start().await;
    server.json("/api/latest", release("1.2.0"));
    server.json("/odd", json!({ "version": "1.2.0", "downloads": [{ "arch": "arm64", "url": "ftp://files.example.com/Proxyboy.zip" }] }));
    server.json("/none", json!({ "version": "1.2.0" }));

    for path in ["/api/latest", "/none"] {
        let result = check(&server.url(path), "1.1.0", "riscv64").await.unwrap();
        assert!(result.update_available);
        assert_eq!(result.download, None);
        assert_eq!(result.arch, "riscv64");
    }
    // A link the app could not download is as good as none.
    assert_eq!(
        check(&server.url("/odd"), "1.1.0", "arm64")
            .await
            .unwrap()
            .download,
        None
    );
}

#[test]
fn rust_architecture_names_map_to_release_names() {
    assert_eq!(release_arch("aarch64"), "arm64");
    assert_eq!(release_arch("x86_64"), "x64");
    assert_eq!(release_arch("arm64"), "arm64");
    assert!(
        ["arm64", "x64"].contains(&machine_arch()),
        "unexpected architecture {}",
        machine_arch()
    );
}

#[tokio::test]
async fn no_published_release_is_not_an_error() {
    let server = TestServer::start().await;
    server.on(
        "/api/latest",
        Answer::new(
            404,
            "application/json",
            r#"{"error":"No release has been published yet."}"#,
        ),
    );

    let result = check(&server.url("/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap();
    assert!(!result.update_available);
    assert_eq!(result.latest_version, None);
    assert_eq!(result.current_version, "1.1.0");
    assert_eq!(result.download, None);
}

#[tokio::test]
async fn a_wrong_address_is_an_error() {
    let server = TestServer::start().await;
    // No route: the server's own 404 page, not the "no release" answer.
    let error = check(&server.url("/api/lates"), "1.1.0", "arm64")
        .await
        .unwrap_err();
    assert!(
        error.contains("HTTP 404") && error.contains("127.0.0.1"),
        "{error}"
    );
}

#[tokio::test]
async fn a_server_error_or_a_garbage_answer_is_an_error() {
    let server = TestServer::start().await;
    server.on(
        "/broken",
        Answer::new(500, "text/plain", "Internal Server Error"),
    );
    server.on(
        "/page",
        Answer::new(200, "text/html", "<!doctype html><title>Proxyboy</title>"),
    );
    server.json("/other", json!({ "name": "something else" }));
    server.json("/weird", json!({ "version": "latest" }));

    let error = check(&server.url("/broken"), "1.1.0", "arm64")
        .await
        .unwrap_err();
    assert!(error.contains("HTTP 500"), "{error}");
    let error = check(&server.url("/page"), "1.1.0", "arm64")
        .await
        .unwrap_err();
    assert!(error.contains("not JSON"), "{error}");
    let error = check(&server.url("/other"), "1.1.0", "arm64")
        .await
        .unwrap_err();
    assert!(error.contains("names no version"), "{error}");
    let error = check(&server.url("/weird"), "1.1.0", "arm64")
        .await
        .unwrap_err();
    assert!(error.contains("not a version number: latest"), "{error}");
}

#[tokio::test]
async fn an_unreachable_server_is_an_error_that_names_the_host() {
    // A port nothing listens on: bind one, then let it go.
    let addr = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    let error = check(&format!("http://{addr}/api/latest"), "1.1.0", "arm64")
        .await
        .unwrap_err();
    assert!(
        error.starts_with(&format!("Could not connect to {addr}: ")),
        "{error}"
    );
    println!("unreachable: {error}");

    let error = check(
        "http://proxyboy-update.invalid/api/latest",
        "1.1.0",
        "arm64",
    )
    .await
    .unwrap_err();
    assert!(
        error.starts_with("Could not connect to proxyboy-update.invalid: "),
        "{error}"
    );
    println!("unknown host: {error}");
}

#[tokio::test]
async fn a_server_that_does_not_answer_times_out() {
    let server = TestServer::start().await;
    server.on(
        "/api/latest",
        Answer {
            delay: Duration::from_secs(30),
            ..Answer::new(200, "application/json", "{}")
        },
    );

    let started = std::time::Instant::now();
    let error = check_within(
        &server.url("/api/latest"),
        "1.1.0",
        "arm64",
        Duration::from_millis(300),
    )
    .await
    .unwrap_err();
    assert!(error.contains("did not answer in time"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn an_empty_or_unusable_address_is_refused_before_any_request() {
    assert_eq!(
        check("  ", "1.1.0", "arm64").await.unwrap_err(),
        "No update server is configured"
    );
    for address in [
        "proxyboy.example.com/api/latest",
        "ftp://proxyboy.example.com/latest",
        "file:///etc/hosts",
        "http://",
    ] {
        let error = check(address, "1.1.0", "arm64").await.unwrap_err();
        assert!(
            error.starts_with("The update server address"),
            "{address}: {error}"
        );
    }
}

/// Proxyboy can be the system proxy; update traffic must not come back through it.
#[tokio::test]
async fn proxy_settings_are_ignored() {
    let server = TestServer::start().await;
    server.json("/api/latest", release("1.2.0"));
    let dead = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    // Every test's client ignores proxies, so setting these does not disturb the others.
    for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(name, format!("http://{dead}"));
    }
    for name in ["NO_PROXY", "no_proxy"] {
        std::env::remove_var(name);
    }

    let result = check(&server.url("/api/latest"), "1.1.0", "arm64").await;
    assert!(result.is_ok(), "the request went to the proxy: {result:?}");
}

/// Certificates are judged by the operating system. A certificate nobody trusts must be
/// refused with a readable error, which also shows that TLS has a crypto provider: without
/// one, building the client panics.
#[tokio::test]
async fn https_with_an_untrusted_certificate_is_refused() {
    use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let key = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let config = tokio_rustls::rustls::ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![key.cert.der().clone()],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.signing_key.serialize_der())),
    )
    .unwrap();
    let server =
        TestServer::start_with(Some(tokio_rustls::TlsAcceptor::from(Arc::new(config)))).await;
    server.json("/api/latest", release("1.2.0"));

    let error = check(
        &format!("https://localhost:{}/api/latest", server.addr.port()),
        "1.1.0",
        "arm64",
    )
    .await
    .unwrap_err();
    println!("untrusted certificate: {error}");
    assert!(
        error.starts_with(&format!(
            "Could not connect to localhost:{}: ",
            server.addr.port()
        )),
        "{error}"
    );
    assert!(
        error.to_ascii_lowercase().contains("certificate"),
        "{error}"
    );
    assert!(
        server.requests().is_empty(),
        "the request was sent despite the certificate"
    );
}

// ---------------------------------------------------------------- download

#[tokio::test]
async fn a_download_is_saved_under_its_name_after_its_checksum_matched() {
    let server = TestServer::start().await;
    let bytes = zip_of(
        &(0..300_000u32)
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<u8>>(),
    );
    server.on(
        "/downloads/Proxyboy-1.2.0-arm64.zip",
        Answer::new(200, "application/zip", bytes.clone()),
    );
    let dir = tempfile::tempdir().unwrap();

    let saved = download(
        &zip_at(
            server.url("/downloads/Proxyboy-1.2.0-arm64.zip"),
            "Proxyboy-1.2.0-arm64.zip",
            &bytes,
        ),
        dir.path(),
    )
    .await
    .unwrap();

    assert_eq!(saved, dir.path().join("Proxyboy-1.2.0-arm64.zip"));
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    assert_eq!(files_in(dir.path()), ["Proxyboy-1.2.0-arm64.zip"]);
}

#[tokio::test]
async fn a_download_without_checksum_or_name_is_named_after_its_url() {
    let server = TestServer::start().await;
    server.on(
        "/files/Proxyboy.zip",
        Answer::new(200, "application/zip", ZIP),
    );
    let dir = tempfile::tempdir().unwrap();
    // The folder is created when it is missing.
    let dest = dir.path().join("Downloads");

    let plain = UpdateDownload {
        url: server.url("/files/Proxyboy.zip"),
        file_name: String::new(),
        size: None,
        sha256: None,
    };
    let saved = download(&plain, &dest).await.unwrap();

    assert_eq!(saved, dest.join("Proxyboy.zip"));
    assert_eq!(std::fs::read(&saved).unwrap(), ZIP);
}

#[tokio::test]
async fn a_checksum_mismatch_is_an_error_and_leaves_nothing_behind() {
    let server = TestServer::start().await;
    server.on(
        "/downloads/Proxyboy-1.2.0-arm64.zip",
        Answer::new(200, "application/zip", zip_of(b"tampered bytes")),
    );
    let dir = tempfile::tempdir().unwrap();

    let expected = zip_at(
        server.url("/downloads/Proxyboy-1.2.0-arm64.zip"),
        "Proxyboy-1.2.0-arm64.zip",
        &zip_of(b"original bytes"),
    );
    let error = download(&expected, dir.path()).await.unwrap_err();

    assert!(error.contains("does not match the checksum"), "{error}");
    assert_eq!(files_in(dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn a_link_that_does_not_return_a_zip_is_refused() {
    let server = TestServer::start().await;
    server.on(
        "/page",
        Answer::new(
            200,
            "text/html",
            "<!doctype html><title>Sign in to download</title>",
        ),
    );
    server.on("/empty", Answer::new(200, "application/zip", ""));
    server.on("/tiny", Answer::new(200, "application/zip", "PK"));
    let dir = tempfile::tempdir().unwrap();

    for path in ["/page", "/empty", "/tiny"] {
        let wanted = UpdateDownload {
            url: server.url(path),
            file_name: "Proxyboy-1.2.0-arm64.zip".into(),
            size: None,
            sha256: None,
        };
        let error = download(&wanted, dir.path()).await.unwrap_err();
        assert!(error.contains("did not send a zip file"), "{path}: {error}");
    }
    assert_eq!(files_in(dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn an_uppercase_checksum_is_accepted() {
    let server = TestServer::start().await;
    server.on("/a.zip", Answer::new(200, "application/zip", ZIP));
    let dir = tempfile::tempdir().unwrap();

    let mut wanted = zip_at(server.url("/a.zip"), "a.zip", ZIP);
    wanted.sha256 = wanted
        .sha256
        .map(|hash| format!(" {} ", hash.to_ascii_uppercase()));
    assert!(download(&wanted, dir.path()).await.is_ok());
}

#[tokio::test]
async fn an_existing_file_is_not_overwritten() {
    let server = TestServer::start().await;
    server.on(
        "/downloads/Proxyboy-1.2.0-arm64.zip",
        Answer::new(200, "application/zip", ZIP),
    );
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("Proxyboy-1.2.0-arm64.zip");
    std::fs::write(&existing, "the user's own file").unwrap();
    let wanted = zip_at(
        server.url("/downloads/Proxyboy-1.2.0-arm64.zip"),
        "Proxyboy-1.2.0-arm64.zip",
        ZIP,
    );

    let first = download(&wanted, dir.path()).await.unwrap();
    let second = download(&wanted, dir.path()).await.unwrap();

    assert_eq!(first, dir.path().join("Proxyboy-1.2.0-arm64 (1).zip"));
    assert_eq!(second, dir.path().join("Proxyboy-1.2.0-arm64 (2).zip"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"the user's own file");
    assert_eq!(std::fs::read(&first).unwrap(), ZIP);
    assert_eq!(std::fs::read(&second).unwrap(), ZIP);
    assert_eq!(
        files_in(dir.path()),
        [
            "Proxyboy-1.2.0-arm64 (1).zip",
            "Proxyboy-1.2.0-arm64 (2).zip",
            "Proxyboy-1.2.0-arm64.zip"
        ]
    );
}

#[tokio::test]
async fn only_http_and_https_urls_are_downloaded() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("source.zip"), "local file").unwrap();
    let local = format!("file://{}", dir.path().join("source.zip").display());
    let dest = tempfile::tempdir().unwrap();

    for url in [
        local.as_str(),
        "ftp://files.example.com/Proxyboy.zip",
        "/Applications/Proxyboy.zip",
        "javascript:alert(1)",
        "",
    ] {
        let wanted = UpdateDownload {
            url: url.to_string(),
            file_name: "Proxyboy.zip".into(),
            size: None,
            sha256: None,
        };
        let error = download(&wanted, dest.path()).await.unwrap_err();
        assert!(error.starts_with("The download address"), "{url}: {error}");
    }
    assert_eq!(files_in(dest.path()), Vec::<String>::new());
}

#[tokio::test]
async fn a_file_name_that_is_a_path_or_not_a_zip_is_refused() {
    let server = TestServer::start().await;
    server.on("/a.zip", Answer::new(200, "application/zip", ZIP));
    server.on("/install.sh", Answer::new(200, "application/zip", ZIP));
    let parent = tempfile::tempdir().unwrap();
    let dest = parent.path().join("Downloads");
    std::fs::create_dir(&dest).unwrap();

    let names = [
        "../evil.zip",
        "../../Library/LaunchAgents/evil.zip",
        "/tmp/evil.zip",
        "sub/evil.zip",
        "sub\\evil.zip",
        "C:evil.zip",
        "..",
        ".zip",
        ".hidden.zip",
        "evil.zip/",
        "evil.sh",
        "evil.zip.sh",
        "evil",
        "evil\n.zip",
        "evil\0.zip",
    ];
    for name in names {
        let wanted = UpdateDownload {
            url: server.url("/a.zip"),
            file_name: name.to_string(),
            size: None,
            sha256: None,
        };
        let error = download(&wanted, &dest).await.unwrap_err();
        assert!(
            error.contains("not a plain .zip file name"),
            "{name:?}: {error}"
        );
    }
    // Without a name the URL decides, and it is held to the same rule.
    let unnamed = UpdateDownload {
        url: server.url("/install.sh"),
        file_name: String::new(),
        size: None,
        sha256: None,
    };
    assert!(download(&unnamed, &dest)
        .await
        .unwrap_err()
        .contains("not a plain .zip file name"));

    assert!(
        server.requests().is_empty(),
        "a refused name must not start a download"
    );
    assert_eq!(files_in(&dest), Vec::<String>::new());
    assert_eq!(files_in(parent.path()), ["Downloads"]);
}

#[tokio::test]
async fn a_failed_or_cut_off_download_leaves_nothing_behind() {
    let server = TestServer::start().await;
    server.on(
        "/cut.zip",
        Answer {
            announced_length: Some(1_000_000),
            ..Answer::new(200, "application/zip", zip_of(&[7u8; 4096]))
        },
    );
    server.on("/short.zip", Answer::new(200, "application/zip", ZIP));
    let dir = tempfile::tempdir().unwrap();
    let wanted = |path: &str, size| UpdateDownload {
        url: server.url(path),
        file_name: "Proxyboy.zip".into(),
        size,
        sha256: None,
    };

    let error = download(&wanted("/missing.zip", None), dir.path())
        .await
        .unwrap_err();
    assert!(error.contains("HTTP 404"), "{error}");
    let error = download(&wanted("/cut.zip", None), dir.path())
        .await
        .unwrap_err();
    assert!(error.starts_with("The download stopped early"), "{error}");
    // No checksum, but the announced size still catches a short file.
    let error = download(
        &wanted("/short.zip", Some(ZIP.len() as u64 + 4)),
        dir.path(),
    )
    .await
    .unwrap_err();
    assert!(error.contains("incomplete (13 of 17 bytes)"), "{error}");

    assert_eq!(files_in(dir.path()), Vec::<String>::new());
}

#[tokio::test]
async fn an_abandoned_download_leaves_nothing_behind() {
    let server = TestServer::start().await;
    server.on(
        "/slow.zip",
        Answer {
            stall_after: Some(64 * 1024),
            ..Answer::new(200, "application/zip", zip_of(&[7u8; 1024 * 1024]))
        },
    );
    let dir = tempfile::tempdir().unwrap();
    let wanted = UpdateDownload {
        url: server.url("/slow.zip"),
        file_name: "Proxyboy.zip".into(),
        size: None,
        sha256: None,
    };

    let dest = dir.path().to_path_buf();
    let task = tokio::spawn(async move { download(&wanted, &dest).await });
    // Underway: the bytes so far sit in a hidden file, not under the final name.
    let started = std::time::Instant::now();
    while files_in(dir.path()).is_empty() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the download never started"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let underway = files_in(dir.path());
    assert!(
        underway.len() == 1
            && underway[0].starts_with(".proxyboy-update-")
            && underway[0].ends_with(".part"),
        "{underway:?}"
    );

    // The window is closed, the app quits: the future is dropped mid-transfer.
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(files_in(dir.path()), Vec::<String>::new());
}

// ---------------------------------------------------------------- preferences

#[test]
fn updates_are_checked_automatically_by_default() {
    let prefs = UpdatePrefs::default();
    assert!(prefs.auto_check);
    assert_eq!(prefs.endpoint, DEFAULT_UPDATE_ENDPOINT);
    assert_eq!(
        serde_json::to_value(&prefs).unwrap(),
        json!({ "endpoint": DEFAULT_UPDATE_ENDPOINT, "autoCheck": true })
    );
}

#[test]
fn the_default_update_address_stays_the_same() {
    // Installs ask this address, and the website keeps serving it.
    assert_eq!(
        DEFAULT_UPDATE_ENDPOINT,
        "https://hexboy.github.io/Proxyboy-website/api/latest"
    );
}

#[test]
fn preferences_from_a_file_with_missing_keys_keep_the_defaults() {
    let prefs: UpdatePrefs =
        serde_json::from_str(r#"{"endpoint":"https://proxyboy.example.com/api/latest"}"#).unwrap();
    assert_eq!(
        prefs,
        UpdatePrefs {
            endpoint: "https://proxyboy.example.com/api/latest".into(),
            auto_check: true
        }
    );
    let prefs: UpdatePrefs = serde_json::from_str(r#"{"autoCheck":false}"#).unwrap();
    assert_eq!(
        prefs,
        UpdatePrefs {
            endpoint: DEFAULT_UPDATE_ENDPOINT.into(),
            auto_check: false
        }
    );
}

#[test]
fn the_address_is_trimmed_and_checked_before_saving() {
    let prefs = UpdatePrefs {
        endpoint: "  http://10.0.0.5:8080/api/latest \n".into(),
        auto_check: false,
    }
    .validated()
    .unwrap();
    assert_eq!(
        prefs,
        UpdatePrefs {
            endpoint: "http://10.0.0.5:8080/api/latest".into(),
            auto_check: false
        }
    );
    // Empty means "the built-in address", which may itself be empty: not configured.
    assert_eq!(
        UpdatePrefs {
            endpoint: "   ".into(),
            auto_check: true
        }
        .validated()
        .unwrap()
        .endpoint,
        DEFAULT_UPDATE_ENDPOINT
    );

    for address in [
        "proxyboy.example.com",
        "ftp://proxyboy.example.com/latest",
        "file:///etc/hosts",
    ] {
        let error = UpdatePrefs {
            endpoint: address.into(),
            auto_check: true,
        }
        .validated()
        .unwrap_err();
        assert!(
            error.starts_with("The update server address"),
            "{address}: {error}"
        );
    }
}

// ---------------------------------------------------------------- live

/// Runs the real check and download against a running update endpoint (the website,
/// github.com/hexboy/Proxyboy-website, run with `bun run dev` or the published one), to
/// prove both halves fit together:
///
/// ```text
/// PROXYBOY_UPDATE_TEST_URL=http://localhost:3000/api/latest \
///   cargo test -p proxyboy --lib update::tests::live_endpoint -- --ignored --nocapture
/// ```
///
/// `PROXYBOY_UPDATE_TEST_VERSION` sets the version to compare with (default 0.0.0, so any
/// release counts as an update). The zip goes to a temporary folder that is removed again.
#[tokio::test]
#[ignore = "needs PROXYBOY_UPDATE_TEST_URL, the address of a running update endpoint"]
async fn live_endpoint_check_and_download() {
    let endpoint = std::env::var("PROXYBOY_UPDATE_TEST_URL").expect("set PROXYBOY_UPDATE_TEST_URL to the update endpoint, e.g. http://localhost:3000/api/latest");
    let current =
        std::env::var("PROXYBOY_UPDATE_TEST_VERSION").unwrap_or_else(|_| "0.0.0".to_string());

    let result = check(&endpoint, &current, machine_arch())
        .await
        .unwrap_or_else(|err| panic!("the check failed: {err}"));
    println!(
        "check of {endpoint} as version {current} on {}:\n{result:#?}",
        machine_arch()
    );

    let Some(wanted) = &result.download else {
        println!(
            "nothing to download: {}",
            if result.latest_version.is_none() {
                "no release is published"
            } else {
                "the release has no zip for this architecture"
            }
        );
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let saved = download(wanted, dir.path())
        .await
        .unwrap_or_else(|err| panic!("the download failed: {err}"));
    let bytes = std::fs::read(&saved).unwrap();
    println!(
        "downloaded {} ({} bytes, sha256 {})",
        saved.display(),
        bytes.len(),
        sha256_hex(&bytes)
    );
    println!(
        "checksum {}",
        if wanted.sha256.is_some() {
            "verified against the endpoint's"
        } else {
            "not announced by the endpoint, so not verified"
        }
    );

    assert_eq!(saved.parent(), Some(dir.path()));
    assert_eq!(files_in(dir.path()).len(), 1);
    if let Some(size) = wanted.size {
        assert_eq!(
            bytes.len() as u64,
            size,
            "the size differs from the announced one"
        );
    }
    assert!(
        bytes.starts_with(b"PK"),
        "the download is not a zip archive"
    );
}
