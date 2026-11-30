//! The entities, one per store of `src/store/*.ts` (ARCHITECTURE.md §4). Created once in
//! main and handed to the views that need them.

pub mod app;
pub mod derived;
pub mod devices;
pub mod flows;
pub mod store;
pub mod ui;
pub mod update;
