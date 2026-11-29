//! The forward proxy: plain HTTP proxying plus HTTPS interception (MITM).
//!
//! `hudsucker` owns the listener, CONNECT handling, TLS termination with per-host
//! certificates and WebSocket relaying. Ordinary requests are answered by the shared
//! [`Pipeline`], which does its own upstream forwarding.

use crate::ca::CertificateAuthority;
use crate::pipeline::{is_websocket_upgrade, Pipeline, RequestContext};
use http_body_util::BodyExt;
use hudsucker::certificate_authority::RcgenAuthority;
use hudsucker::hyper::{Method, Request};
use hudsucker::rustls::crypto::aws_lc_rs;
use hudsucker::{Body, HttpContext, HttpHandler, Proxy, RequestOrResponse};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// How many per-host certificates are kept in memory.
const CERT_CACHE_SIZE: u64 = 2_000;

#[derive(Clone)]
struct Handler {
    pipeline: Arc<Pipeline>,
}

impl HttpHandler for Handler {
    async fn handle_request(&mut self, ctx: &HttpContext, req: Request<Body>) -> RequestOrResponse {
        let context = RequestContext {
            client_addr: ctx.client_addr,
            exposed: None,
        };

        // CONNECT and WebSocket upgrades go back to hudsucker, which tunnels or relays them.
        if req.method() == Method::CONNECT {
            if let Some(authority) = req.uri().authority() {
                if self.pipeline.is_ssl_excluded(authority.host()) {
                    self.pipeline.record_tunnel(authority.as_str(), &context);
                }
            }
            return RequestOrResponse::Request(req);
        }
        if is_websocket_upgrade(&req) {
            let (mut parts, body) = req.into_parts();
            self.pipeline.route_websocket(&mut parts, &context);
            return RequestOrResponse::Request(Request::from_parts(parts, body));
        }

        let response = self.pipeline.handle(req, context).await;
        RequestOrResponse::Response(
            response.map(|body| Body::from(body.map_err(hudsucker::Error::from).boxed())),
        )
    }

    async fn should_intercept_connect(&mut self, _ctx: &HttpContext, req: &Request<Body>) -> bool {
        !req.uri()
            .host()
            .is_some_and(|host| self.pipeline.is_ssl_excluded(host))
    }
}

/// A running forward proxy.
pub struct ForwardHandle {
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl ForwardHandle {
    /// Stops accepting connections. Open connections get a moment to finish, then are cut.
    pub async fn stop(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if tokio::time::timeout(Duration::from_secs(2), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
        }
    }
}

impl Drop for ForwardHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Starts the forward proxy on an already bound listener.
pub fn spawn(
    listener: TcpListener,
    ca: &CertificateAuthority,
    pipeline: Arc<Pipeline>,
) -> Result<ForwardHandle, String> {
    let issuer = ca.issuer().map_err(|e| e.to_string())?;
    let (shutdown, stopped) = oneshot::channel::<()>();
    let proxy = Proxy::builder()
        .with_listener(listener)
        .with_ca(RcgenAuthority::new(
            issuer,
            CERT_CACHE_SIZE,
            aws_lc_rs::default_provider(),
        ))
        .with_rustls_connector(aws_lc_rs::default_provider())
        .with_http_handler(Handler { pipeline })
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .build()
        .map_err(|e| format!("Could not start the proxy: {e}"))?;

    let task = tokio::spawn(async move {
        if let Err(err) = proxy.start().await {
            tracing::error!("forward proxy stopped: {err}");
        }
    });
    Ok(ForwardHandle {
        shutdown: Some(shutdown),
        task,
    })
}
