//! Application state shared by the commands, kept by Tauri. The engine's state and the
//! files it is saved to are in `proxy_host`.

use proxy_host::mcp::McpServer;
use proxy_host::Core;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;

pub struct AppState {
    pub core: Core,
    pub mcp: Arc<McpServer>,
    /// Running flow streams, by subscription id.
    pub subscriptions: Mutex<HashMap<u64, JoinHandle<()>>>,
    pub next_subscription: AtomicU64,
}
