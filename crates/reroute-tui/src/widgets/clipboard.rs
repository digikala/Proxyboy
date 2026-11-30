//! The clipboard, for every "copy" of the app (a URL, a curl command, a body, a
//! snippet).
//!
//! PLAN.md section 2 wanted crossterm's OSC 52 `CopyToClipboard` first, since that
//! reaches the local clipboard through SSH and tmux. In crossterm 0.29 the `clipboard`
//! module is behind the `osc52` feature (`crossterm/src/lib.rs`: `#[cfg(feature =
//! "osc52")] pub mod clipboard`), which pulls in `base64`, and Cargo.toml enables only
//! `event-stream`. So this is arboard alone until the lead turns the feature on; the
//! OSC 52 path then goes first in `copy`, before arboard.

/// Puts `text` on the system clipboard. The error is the message the toast shows.
pub fn copy(text: &str) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.set_text(text).map_err(|e| e.to_string())
}
