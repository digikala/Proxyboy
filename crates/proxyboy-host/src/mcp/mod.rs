//! The MCP endpoint: lets AI agents on this Mac read captured traffic and manage rules.
//!
//! It is a Streamable HTTP server on `127.0.0.1` only, off until the user switches it on
//! in Settings. Requests are served without sessions, so an agent stays connected across
//! restarts of the app.

mod tools;
mod view;

#[cfg(test)]
mod tests;

use crate::core::{Core, ProxyStatus};
use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ServerBuilder;
use proxyboy_core::Rules;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use tools::ProxyboyTools;

/// Away from 9090 and its neighbours, which development tools like to take.
pub const DEFAULT_PORT: u16 = 9191;
/// The only path that is served.
const ENDPOINT_PATH: &str = "/mcp";

/// What the user chose under Settings → AI agents. Saved as `mcp.json`; like the update
/// preferences these belong to the app shell, so saving them never touches the proxy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct McpPrefs {
    /// Off until the user opts in: captured traffic can hold credentials.
    pub enabled: bool,
    pub port: u16,
}

impl Default for McpPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
        }
    }
}

impl McpPrefs {
    /// The preferences as they may be saved.
    pub fn validated(self) -> Result<Self, String> {
        if self.port == 0 {
            return Err("The MCP port must be between 1 and 65535".to_string());
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub enabled: bool,
    pub port: u16,
    pub running: bool,
    /// The address an agent connects to.
    pub url: String,
    /// Why the endpoint is enabled but not running.
    pub error: Option<String>,
}

/// Something an agent changed that the window has to pick up.
// Sent once per change made by an agent, so the size of the rules variant does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Change {
    Rules { rules: Rules, status: ProxyStatus },
    Capturing(bool),
}

/// Called after every change made through the endpoint.
pub type Notify = Arc<dyn Fn(Change) + Send + Sync>;

type HttpResponse = Response<BoxBody<Bytes, Infallible>>;
type McpService = StreamableHttpService<ProxyboyTools, LocalSessionManager>;

struct Running {
    addr: SocketAddr,
    /// The port that was asked for; differs from `addr` only for port 0 in tests.
    requested_port: u16,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl Running {
    async fn stop(mut self) {
        self.cancel.cancel();
        // The task ends on its own; do not wait forever for it before the port is reused.
        if tokio::time::timeout(Duration::from_secs(2), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
        }
    }
}

struct Inner {
    prefs: McpPrefs,
    running: Option<Running>,
    error: Option<String>,
}

pub struct McpServer {
    core: Core,
    notify: Notify,
    inner: tokio::sync::Mutex<Inner>,
}

impl McpServer {
    /// Nothing listens until [`McpServer::apply`] is called with enabled preferences.
    pub fn new(core: Core, notify: Notify) -> Self {
        Self {
            core,
            notify,
            inner: tokio::sync::Mutex::new(Inner {
                prefs: McpPrefs::default(),
                running: None,
                error: None,
            }),
        }
    }

    /// Starts, stops or moves the endpoint to match `prefs`. A port that cannot be opened
    /// is reported in the status rather than returned, like the proxy's own port.
    pub async fn apply(&self, prefs: McpPrefs) -> McpStatus {
        let mut inner = self.inner.lock().await;
        let keep = prefs.enabled
            && inner
                .running
                .as_ref()
                .is_some_and(|running| running.requested_port == prefs.port);
        if !keep {
            if let Some(running) = inner.running.take() {
                running.stop().await;
            }
        }
        inner.error = None;
        if prefs.enabled && inner.running.is_none() {
            match self.start(prefs.port).await {
                Ok(running) => inner.running = Some(running),
                Err(error) => inner.error = Some(error),
            }
        }
        inner.prefs = prefs;
        Self::status_of(&inner)
    }

    pub async fn status(&self) -> McpStatus {
        Self::status_of(&*self.inner.lock().await)
    }

    fn status_of(inner: &Inner) -> McpStatus {
        let port = inner
            .running
            .as_ref()
            .map_or(inner.prefs.port, |running| running.addr.port());
        McpStatus {
            enabled: inner.prefs.enabled,
            port: inner.prefs.port,
            running: inner.running.is_some(),
            url: format!("http://127.0.0.1:{port}{ENDPOINT_PATH}"),
            error: inner.error.clone(),
        }
    }

    async fn start(&self, port: u16) -> Result<Running, String> {
        // Catch the two mistakes that would otherwise show up as a confusing bind error
        // on whichever side starts second.
        if port != 0 {
            if port == self.core.engine.settings().await.port {
                return Err(format!(
                    "Port {port} is the proxy's own port. Choose another one."
                ));
            }
            let rules = self.core.engine.rules().await;
            if rules.exposed_ports_enabled
                && rules
                    .exposed_ports
                    .iter()
                    .any(|rule| rule.enabled && rule.local_port == port)
            {
                return Err(format!(
                    "Port {port} is used by an exposed port. Choose another one."
                ));
            }
        }
        // Loopback only, whatever the proxy's own "allow LAN" setting says.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|err| match err.kind() {
                std::io::ErrorKind::AddrInUse => {
                    format!("Port {port} is already in use by another program.")
                }
                _ => format!("Cannot listen on port {port}: {err}"),
            })?;
        let addr = listener.local_addr().map_err(|err| err.to_string())?;

        let cancel = CancellationToken::new();
        let config = StreamableHttpServerConfig::default()
            // No sessions: every request stands alone, so restarting the app loses nothing.
            .with_legacy_session_mode(false)
            .with_json_response(true)
            // The default host list is loopback only, which stops DNS rebinding. On top of
            // that, no browser page may call the endpoint: every Origin is refused.
            .enforce_origin_validation()
            .with_cancellation_token(cancel.child_token());
        let (core, notify) = (self.core.clone(), Arc::clone(&self.notify));
        let service: McpService = StreamableHttpService::new(
            move || Ok(ProxyboyTools::new(core.clone(), Arc::clone(&notify))),
            Arc::default(),
            config,
        );

        let task = tokio::spawn(serve(listener, service, cancel.clone()));
        Ok(Running {
            addr,
            requested_port: port,
            cancel,
            task,
        })
    }
}

/// Accepts connections until `cancel` fires. Ending this task ends its connections too.
async fn serve(listener: TcpListener, service: McpService, cancel: CancellationToken) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let service = service.clone();
                connections.spawn(async move {
                    let handler = service_fn(move |request: Request<Incoming>| {
                        let service = service.clone();
                        async move { Ok::<_, Infallible>(respond(service, request).await) }
                    });
                    // Errors here are clients hanging up mid-request; nothing to act on.
                    let _ = ServerBuilder::new(TokioExecutor::new()).serve_connection(TokioIo::new(stream), handler).await;
                });
            }
            // Reap finished connections so the set does not grow forever.
            Some(_) = connections.join_next() => {}
        }
    }
}

async fn respond(mut service: McpService, request: Request<Incoming>) -> HttpResponse {
    if request.uri().path() != ENDPOINT_PATH {
        let body = Full::new(Bytes::from_static(b"Proxyboy's MCP endpoint is at /mcp\n")).boxed();
        let mut response = Response::new(body);
        *response.status_mut() = StatusCode::NOT_FOUND;
        return response;
    }
    match tower_service::Service::call(&mut service, request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}
