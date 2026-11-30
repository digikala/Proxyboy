//! The tools' screens, from `crates/proxyboy-app/src/screens/`. Each is a `draw` beside
//! the handlers the frame passes its events to while the screen is shown
//! (CONVENTIONS.md, Framework). The screens not here yet are the frame's labelled
//! placeholders (`views/frame.rs`) until their packages land.

pub mod connect;
pub mod diff;
pub mod expose;
pub mod mock;
pub mod redirect;
pub mod rules;
pub mod script;
pub mod trace;
pub mod update_dialog;
