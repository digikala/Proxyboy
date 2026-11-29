//! Names the application behind a local connection ("curl", "adb", ...).
//!
//! Lookups run in the background so they never delay a request: a flow or trace line is
//! stored with a placeholder name and renamed once `lsof` answers.

use crate::store::FlowStore;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
#[cfg(not(windows))]
use std::time::Duration;

/// Shown for a local connection until, or unless, its process is found.
const LOCAL_FALLBACK: &str = if cfg!(windows) { "This PC" } else { "This Mac" };
const MAX_ENTRIES: usize = 4096;

enum Entry {
    Known(String),
    /// Lookup in flight; these flows and trace lines get the name when it lands.
    Pending(Vec<u64>),
}

#[derive(Default)]
pub struct ClientNames {
    cache: Mutex<HashMap<SocketAddr, Entry>>,
}

impl ClientNames {
    /// The best name available right now. Remote clients are named by IP address.
    pub fn name_for(&self, addr: SocketAddr) -> String {
        if !addr.ip().is_loopback() {
            return addr.ip().to_string();
        }
        match self.cache.lock().unwrap().get(&addr) {
            Some(Entry::Known(name)) => name.clone(),
            _ => LOCAL_FALLBACK.to_string(),
        }
    }

    /// Makes sure a lookup is running for `addr` and that the flow or trace line `id` is
    /// renamed when it finishes.
    pub fn resolve_later(self: &Arc<Self>, addr: SocketAddr, id: u64, store: &Arc<FlowStore>) {
        if !addr.ip().is_loopback() {
            return;
        }
        {
            let mut cache = self.cache.lock().unwrap();
            match cache.get_mut(&addr) {
                Some(Entry::Known(_)) => return,
                Some(Entry::Pending(waiting)) => {
                    waiting.push(id);
                    return;
                }
                None => {
                    if cache.len() >= MAX_ENTRIES {
                        // Ports are reused over time, so old answers go stale anyway.
                        cache.retain(|_, entry| matches!(entry, Entry::Pending(_)));
                    }
                    cache.insert(addr, Entry::Pending(vec![id]));
                }
            }
        }
        let names = Arc::clone(self);
        let store = Arc::clone(store);
        tokio::spawn(async move {
            let name = lookup(addr.port())
                .await
                .unwrap_or_else(|| LOCAL_FALLBACK.to_string());
            let waiting = match names
                .cache
                .lock()
                .unwrap()
                .insert(addr, Entry::Known(name.clone()))
            {
                Some(Entry::Pending(waiting)) => waiting,
                _ => Vec::new(),
            };
            if name != LOCAL_FALLBACK {
                for id in waiting {
                    store.set_client(id, name.clone());
                }
            }
        });
    }
}

/// Asks Windows which process owns the local TCP port.
#[cfg(windows)]
async fn lookup(port: u16) -> Option<String> {
    tokio::task::spawn_blocking(move || crate::windows::process_on_port(port))
        .await
        .ok()?
        .map(friendly_name)
}

/// Asks `lsof` which process owns the local TCP port.
#[cfg(not(windows))]
async fn lookup(port: u16) -> Option<String> {
    let command = tokio::process::Command::new("/usr/sbin/lsof")
        .args([
            "-nP",
            "+c",
            "0",
            &format!("-iTCP:{port}"),
            "-sTCP:ESTABLISHED",
            "-Fcn",
        ])
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(3), command)
        .await
        .ok()?
        .ok()?;
    parse_lsof(&String::from_utf8_lossy(&output.stdout), port).map(friendly_name)
}

/// Finds the process whose *local* end is `port`. The proxy itself also shows up for
/// the same connection, with `port` on the remote side of the arrow.
#[cfg_attr(windows, allow(dead_code))]
fn parse_lsof(output: &str, port: u16) -> Option<String> {
    let local_marker = format!(":{port}->");
    let mut command = None;
    for line in output.lines() {
        if let Some(name) = line.strip_prefix('c') {
            command = Some(name.to_string());
        } else if let Some(connection) = line.strip_prefix('n') {
            if connection.contains(&local_marker) {
                return command;
            }
        }
    }
    None
}

fn friendly_name(command: String) -> String {
    if command.starts_with("qemu-system") {
        "Android Emulator".to_string()
    } else if command == "com.apple.WebKit.Networking" {
        "WebKit".to_string()
    } else {
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_process_with_the_port_on_its_local_side() {
        let output = "p812\ncproxyboy\nf31\nn127.0.0.1:9090->127.0.0.1:51844\np4410\nccurl\nf5\nn127.0.0.1:51844->127.0.0.1:9090\n";
        assert_eq!(parse_lsof(output, 51844).as_deref(), Some("curl"));
        assert_eq!(parse_lsof(output, 9090).as_deref(), Some("proxyboy"));
        assert_eq!(parse_lsof(output, 1234), None);
    }

    #[test]
    fn remote_clients_are_named_by_address() {
        let names = ClientNames::default();
        assert_eq!(
            names.name_for("192.168.1.44:50000".parse().unwrap()),
            "192.168.1.44"
        );
        assert_eq!(
            names.name_for("127.0.0.1:50000".parse().unwrap()),
            LOCAL_FALLBACK
        );
    }
}
