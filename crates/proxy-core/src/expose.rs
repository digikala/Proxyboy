//! Exposed port listeners: a local port that forwards every request to one remote host.

use crate::pipeline::{Pipeline, RequestContext};
use crate::rules::ExposedPort;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ServerBuilder;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};

/// A running exposed port listener. Dropping it closes the port and its connections.
pub struct ExposeHandle {
    task: JoinHandle<()>,
}

impl Drop for ExposeHandle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Binds `addr`, waiting briefly if it is still held. A listener that was just replaced
/// (same port, new settings) is closed when its task is cancelled, which happens a
/// moment after the handle is dropped; without the wait the new one would report the
/// port as busy.
async fn bind_with_patience(addr: SocketAddr) -> std::io::Result<TcpListener> {
    let mut attempts = 0;
    loop {
        match TcpListener::bind(addr).await {
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse && attempts < 5 => {
                attempts += 1;
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            }
            result => return result,
        }
    }
}

/// Binds `rule.local_port` and serves it until the handle is dropped.
pub async fn spawn(
    rule: ExposedPort,
    bind_ip: IpAddr,
    pipeline: Arc<Pipeline>,
) -> std::io::Result<ExposeHandle> {
    let listener = bind_with_patience(SocketAddr::new(bind_ip, rule.local_port)).await?;
    let shared = Arc::new(rule);

    let task = tokio::spawn(async move {
        // Owning the connection tasks here means aborting this task ends them too.
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let Ok((stream, client_addr)) = accepted else { continue };
                    let pipeline = Arc::clone(&pipeline);
                    let rule = Arc::clone(&shared);
                    connections.spawn(async move {
                        let service = service_fn(move |req| {
                            let pipeline = Arc::clone(&pipeline);
                            let context = RequestContext { client_addr, exposed: Some(Arc::clone(&rule)) };
                            async move { Ok::<_, Infallible>(pipeline.handle(req, context).await) }
                        });
                        // Errors here are clients hanging up mid-request; nothing to act on.
                        let _ = ServerBuilder::new(TokioExecutor::new()).serve_connection(TokioIo::new(stream), service).await;
                    });
                }
                // Reap finished connections so the set does not grow forever.
                Some(_) = connections.join_next() => {}
            }
        }
    });

    Ok(ExposeHandle { task })
}
