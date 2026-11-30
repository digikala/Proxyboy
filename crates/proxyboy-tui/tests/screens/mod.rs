//! WP20: the screens at the three sizes, a key-driven run through the real `update`, and
//! the six themes (ARCHITECTURE.md D10, PLAN.md section 3).
//!
//! The crate is a binary, so an integration test under `tests/` cannot reach the model or
//! the views; this suite lives in `tests/screens/` as PLAN.md lays out, and `main.rs`
//! mounts it under `cfg(test)`. Most screens are snapshotted beside their code by their
//! own package (`src/**/snapshots/`); `coverage` fills what those leave out, so every
//! screen and popup has a snapshot at 80x24, 120x40 and 200x60.

mod coverage;
mod fixture;
mod keys;
mod themes;
