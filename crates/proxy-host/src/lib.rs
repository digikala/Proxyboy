//! The Proxyboy shell logic that has no UI: the engine's state and the files it is saved
//! to, the flow stream, the MCP endpoint, the update check and the integrations with the
//! host machine. The Tauri shell and the GPUI app both build on it.

pub mod core;
pub mod files;
pub mod mcp;
pub mod stream;
pub mod system;
pub mod update;

pub use self::core::{CaInfo, Core, ProxyStatus, RulesEdit, MOCKS_DIR};
pub use stream::{replay, Batcher, BATCH_WINDOW};
