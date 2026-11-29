//! Trusting the root certificate on this Mac.

use super::run;
use std::path::Path;
use std::time::Duration;

/// True when macOS currently trusts the certificate as a root.
pub async fn is_trusted(cert: &Path) -> bool {
    // -l: the certificate is a CA; -L: no network fetches, so this stays fast offline.
    run(
        "/usr/bin/security",
        [
            OsArg::S("verify-cert"),
            OsArg::S("-c"),
            OsArg::P(cert),
            OsArg::S("-l"),
            OsArg::S("-L"),
            OsArg::S("-p"),
            OsArg::S("basic"),
        ],
        Duration::from_secs(10),
    )
    .await
    .is_ok()
}

/// Adds the certificate to the login keychain as a trusted root. macOS shows its own
/// password prompt; cancelling it surfaces as an error.
pub async fn install_and_trust(cert: &Path) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    let keychain = format!("{home}/Library/Keychains/login.keychain-db");
    run(
        "/usr/bin/security",
        [
            OsArg::S("add-trusted-cert"),
            OsArg::S("-r"),
            OsArg::S("trustRoot"),
            OsArg::S("-k"),
            OsArg::S(&keychain),
            OsArg::P(cert),
        ],
        // The user may take a while at the password prompt.
        Duration::from_secs(180),
    )
    .await
    .map(|_| ())
    .map_err(|err| {
        if err.contains("canceled") || err.contains("cancelled") {
            "The certificate was not trusted: the password prompt was cancelled".to_string()
        } else {
            err
        }
    })
}

/// Lets string and path arguments share one argument list.
enum OsArg<'a> {
    S(&'a str),
    P(&'a Path),
}

impl AsRef<std::ffi::OsStr> for OsArg<'_> {
    fn as_ref(&self) -> &std::ffi::OsStr {
        match self {
            OsArg::S(s) => s.as_ref(),
            OsArg::P(p) => p.as_os_str(),
        }
    }
}
