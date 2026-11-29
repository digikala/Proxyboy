//! Integrations with the host machine and attached devices. On macOS everything here
//! shells out to tools that ship with macOS, Xcode or the Android SDK; on Windows the
//! system proxy and the certificate store are reached through the Windows API.
//!
//! The rest of the app uses [`system_proxy`] and [`trust`] without knowing which
//! system is underneath.

pub mod adb;
pub mod simctl;

#[cfg(not(windows))]
pub mod keychain;
#[cfg(not(windows))]
pub mod macos_proxy;
#[cfg(windows)]
pub mod windows_proxy;
#[cfg(windows)]
pub mod windows_trust;

#[cfg(not(windows))]
pub use {keychain as trust, macos_proxy as system_proxy};
#[cfg(windows)]
pub use {windows_proxy as system_proxy, windows_trust as trust};

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

/// Runs a command to completion and returns its stdout. A non-zero exit becomes an
/// error carrying the tool's own message.
pub async fn run<I, S>(program: &str, args: I, timeout: Duration) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(program);
    command.args(args).kill_on_drop(true);
    // CREATE_NO_WINDOW: a console tool started from a windowed app would otherwise
    // flash a console window.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let output = command.output();
    let output = tokio::time::timeout(timeout, output)
        .await
        .map_err(|_| format!("{program} did not answer in time"))?
        .map_err(|err| format!("Could not run {program}: {err}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let message = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        Err(if message.is_empty() {
            format!("{program} failed ({})", output.status)
        } else {
            message.to_string()
        })
    }
}

/// Shows a file in Finder or File Explorer, selected.
pub async fn reveal(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(path);
        explorer(&select).await
    }
    #[cfg(not(windows))]
    {
        run(
            "/usr/bin/open",
            [OsStr::new("-R"), path.as_os_str()],
            Duration::from_secs(10),
        )
        .await
        .map(|_| ())
    }
}

/// Opens a web address in the default browser.
pub async fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        explorer(OsStr::new(url)).await
    }
    #[cfg(not(windows))]
    {
        run("/usr/bin/open", [url], Duration::from_secs(10))
            .await
            .map(|_| ())
    }
}

/// Hands one argument to File Explorer. Its exit code is not checked: Explorer exits
/// with 1 even when it did what was asked.
#[cfg(windows)]
async fn explorer(arg: &OsStr) -> Result<(), String> {
    let status = Command::new("explorer.exe")
        .arg(arg)
        .kill_on_drop(true)
        .status();
    match tokio::time::timeout(Duration::from_secs(10), status).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(err)) => Err(format!("Could not run File Explorer: {err}")),
        Err(_) => Err("File Explorer did not answer in time".to_string()),
    }
}
