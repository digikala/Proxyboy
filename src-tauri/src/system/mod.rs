//! Integrations with the host machine and attached devices. Everything here shells out
//! to tools that ship with macOS, Xcode or the Android SDK.

pub mod adb;
pub mod keychain;
pub mod macos_proxy;
pub mod simctl;

use std::ffi::OsStr;
use std::time::Duration;
use tokio::process::Command;

/// Runs a command to completion and returns its stdout. A non-zero exit becomes an
/// error carrying the tool's own message.
pub async fn run<I, S>(program: &str, args: I, timeout: Duration) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new(program).args(args).kill_on_drop(true).output();
    let output = tokio::time::timeout(timeout, output)
        .await
        .map_err(|_| format!("{program} did not answer in time"))?
        .map_err(|err| format!("Could not run {program}: {err}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let message = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
        Err(if message.is_empty() { format!("{program} failed ({})", output.status) } else { message.to_string() })
    }
}
