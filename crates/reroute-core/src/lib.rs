//! Reroute's engine: an HTTP(S) debugging proxy with capture, mocks, redirects and scripts.
//!
//! - [`Engine`] starts and stops the listeners and applies settings and rules.
//! - [`store::FlowStore`] holds captured request/response pairs and broadcasts changes.
//! - [`trace`] is the trace lines an app sends to sit between its requests.
//! - [`rules`] defines mocks, redirects, scripts and exposed ports.
//! - [`kv`] is the key-value store scripts share, kept across runs.
//! - [`devices`] is the list of devices paired to use the exposed ports that ask for it.
//! - [`network`] lists the networks this Mac is on, for telling a device which address to use.
//!
//! The crate has no UI dependency, so it can be driven from tests and from the
//! `headless` example as well as from the desktop app.

pub mod body;
pub mod ca;
mod client_info;
pub mod devices;
pub mod engine;
mod expose;
pub mod flow;
mod forward;
pub mod kv;
pub mod network;
pub mod pipeline;
pub mod rules;
pub mod script;
pub mod store;
pub mod trace;
mod upstream;
#[cfg(windows)]
mod windows;

pub use devices::{Device, DeviceAccess, DeviceList};
pub use engine::{Engine, EngineError, EngineStatus, ExposedListenerStatus, Settings};
pub use flow::{FlowDetail, FlowEvent, FlowSummary, SearchScope};
pub use kv::{KvEntry, KvError, KvSnapshot, KvStore};
pub use network::{Network, NetworkKind};
pub use rules::Rules;
pub use trace::{TraceLevel, TraceLine};
