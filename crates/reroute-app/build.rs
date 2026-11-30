//! On Windows, links the app icon (packaging/icon.ico) into Reroute.exe as icon resource 1:
//! gpui's Windows platform loads that one for the window, the taskbar and Alt+Tab, and
//! Explorer shows it for the file. Nothing to do on macOS, where the bundle carries
//! icon.icns (`cargo xtask bundle`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_icon();
    }
}

// The Windows targets are MSVC ones, built on Windows only, so the host decides whether
// embed-resource is there (it is a Windows-only build dependency).
#[cfg(windows)]
fn embed_windows_icon() {
    println!("cargo:rerun-if-changed=packaging/reroute.rc");
    println!("cargo:rerun-if-changed=packaging/icon.ico");
    embed_resource::compile_for("packaging/reroute.rc", ["Reroute"], embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}

#[cfg(not(windows))]
fn embed_windows_icon() {}
