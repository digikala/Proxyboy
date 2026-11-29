//! Runs the engine without the desktop app and prints each request as it completes.
//!
//!     cargo run -p proxyboy-core --example headless -- [port] [data-dir]
//!     curl -x http://127.0.0.1:9090 --cacert <data-dir>/ca/proxyboy-ca.pem https://example.com/

use proxyboy_core::flow::{FlowEvent, FlowState};
use proxyboy_core::{Engine, Rules, Settings};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().map(|p| p.parse()).transpose()?.unwrap_or(9090);
    let data_dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("proxyboy-headless"));

    let engine = Engine::new(
        &data_dir,
        Settings {
            port,
            ..Settings::default()
        },
        Rules::default(),
    )?;
    let mut events = engine.store().subscribe();
    let status = engine.start().await;
    if let Some(error) = status.error {
        return Err(error.into());
    }
    println!("Listening on {}:{}", status.addresses[0], status.port);
    println!("Root certificate: {}", engine.ca().cert_path.display());

    loop {
        match events.recv().await {
            Ok(FlowEvent::Upsert { flows }) => {
                for flow in flows.iter().filter(|f| f.state != FlowState::Pending) {
                    let status = flow
                        .status
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "ERR".into());
                    let note = flow
                        .error
                        .as_deref()
                        .map(|e| format!("  ({e})"))
                        .unwrap_or_default();
                    println!(
                        "{:>5} {:<7} {} {} [{}]{note}",
                        flow.id, flow.method, status, flow.url, flow.client
                    );
                }
            }
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => break,
        }
    }
    Ok(())
}
