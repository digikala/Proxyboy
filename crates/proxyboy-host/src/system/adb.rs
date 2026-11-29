//! Android devices and emulators, through `adb`.

use super::run;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::OnceCell;

const TIMEOUT: Duration = Duration::from_secs(15);
/// Where the certificate is copied on the device.
pub const DEVICE_CERT_PATH: &str = "/sdcard/Download/proxyboy-ca.crt";

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDevice {
    pub serial: String,
    pub model: String,
    pub state: String,
    pub is_emulator: bool,
    /// Current global http_proxy on the device, empty when none.
    pub proxy: String,
}

static ADB: OnceCell<Option<PathBuf>> = OnceCell::const_new();

/// Finds adb. Apps started from Finder do not see the shell's PATH, so the usual SDK
/// locations are checked first and the login shell is asked last.
async fn adb_path() -> Result<&'static Path, String> {
    let found = ADB
        .get_or_init(|| async {
            let mut candidates: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
                .iter()
                .filter_map(std::env::var_os)
                .map(|sdk| PathBuf::from(sdk).join("platform-tools").join(ADB_NAME))
                .collect();
            candidates.extend(usual_places());
            // On Windows a windowed app does see the user's PATH.
            if let Some(path) = std::env::var_os("PATH") {
                candidates.extend(std::env::split_paths(&path).map(|dir| dir.join(ADB_NAME)));
            }
            if let Some(path) = candidates.into_iter().find(|p| p.is_file()) {
                return Some(path);
            }
            from_login_shell().await
        })
        .await;
    found.as_deref().ok_or_else(|| {
        "adb was not found. Install the Android SDK platform tools, or add adb to your PATH."
            .to_string()
    })
}

#[cfg(windows)]
const ADB_NAME: &str = "adb.exe";
#[cfg(not(windows))]
const ADB_NAME: &str = "adb";

/// Where Android Studio and the package managers put adb.
#[cfg(windows)]
fn usual_places() -> Vec<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| {
            PathBuf::from(local)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join(ADB_NAME)
        })
        .into_iter()
        .collect()
}

#[cfg(not(windows))]
fn usual_places() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    vec![
        PathBuf::from(format!("{home}/Library/Android/sdk/platform-tools/adb")),
        PathBuf::from("/opt/homebrew/bin/adb"),
        PathBuf::from("/usr/local/bin/adb"),
    ]
}

#[cfg(windows)]
async fn from_login_shell() -> Option<PathBuf> {
    None
}

/// Asks the login shell, whose PATH has what the user set up in their profile.
#[cfg(not(windows))]
async fn from_login_shell() -> Option<PathBuf> {
    let from_shell = run(
        "/bin/zsh",
        ["-lic", "command -v adb"],
        Duration::from_secs(10),
    )
    .await
    .ok()?;
    // An interactive shell may print a banner; the path is the last line.
    from_shell
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.starts_with('/'))
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

async fn adb(args: &[&str]) -> Result<String, String> {
    let path = adb_path().await?;
    run(&path.to_string_lossy(), args, TIMEOUT).await
}

fn check_serial(serial: &str) -> Result<(), String> {
    // Serials are passed as an argument (never through a shell), but reject anything odd anyway.
    let ok = !serial.is_empty()
        && serial
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
    if ok {
        Ok(())
    } else {
        Err(format!("Invalid device serial: {serial}"))
    }
}

pub async fn list_devices() -> Result<Vec<AndroidDevice>, String> {
    let mut devices = parse_devices(&adb(&["devices", "-l"]).await?);
    for device in &mut devices {
        if device.state == "device" {
            let value = adb(&[
                "-s",
                &device.serial,
                "shell",
                "settings",
                "get",
                "global",
                "http_proxy",
            ])
            .await
            .unwrap_or_default();
            device.proxy = normalize_proxy(&value);
        }
    }
    Ok(devices)
}

/// Points the device at the proxy. `adb reverse` makes the Mac's port reachable as
/// localhost on the device, which works the same for emulators and USB devices.
pub async fn set_proxy(serial: &str, port: u16) -> Result<(), String> {
    check_serial(serial)?;
    let forward = format!("tcp:{port}");
    adb(&["-s", serial, "reverse", &forward, &forward]).await?;
    adb(&[
        "-s",
        serial,
        "shell",
        "settings",
        "put",
        "global",
        "http_proxy",
        &format!("localhost:{port}"),
    ])
    .await?;
    Ok(())
}

pub async fn clear_proxy(serial: &str, port: u16) -> Result<(), String> {
    check_serial(serial)?;
    // ":0" is Android's way of saying "no proxy"; deleting the key leaves a stale cache on some versions.
    adb(&[
        "-s",
        serial,
        "shell",
        "settings",
        "put",
        "global",
        "http_proxy",
        ":0",
    ])
    .await?;
    let _ = adb(&["-s", serial, "reverse", "--remove", &format!("tcp:{port}")]).await;
    Ok(())
}

/// Copies the certificate to the device and opens the security settings, where the
/// user finishes the install (Android does not allow doing that part remotely).
pub async fn push_certificate(serial: &str, cert: &Path) -> Result<String, String> {
    check_serial(serial)?;
    adb(&[
        "-s",
        serial,
        "push",
        &cert.to_string_lossy(),
        DEVICE_CERT_PATH,
    ])
    .await?;
    let _ = adb(&[
        "-s",
        serial,
        "shell",
        "am",
        "start",
        "-a",
        "android.settings.SECURITY_SETTINGS",
    ])
    .await;
    Ok(DEVICE_CERT_PATH.to_string())
}

fn parse_devices(output: &str) -> Vec<AndroidDevice> {
    output
        .lines()
        .skip_while(|line| !line.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            let state = fields.next()?;
            let model = fields
                .find_map(|field| field.strip_prefix("model:"))
                .unwrap_or("")
                .replace('_', " ");
            Some(AndroidDevice {
                serial: serial.to_string(),
                model,
                state: state.to_string(),
                is_emulator: serial.starts_with("emulator-"),
                proxy: String::new(),
            })
        })
        .collect()
}

fn normalize_proxy(value: &str) -> String {
    match value.trim() {
        "" | "null" | ":0" => String::new(),
        proxy => proxy.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_output() {
        let output = "* daemon started successfully\nList of devices attached\nemulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1\nR58M12ABCDE            unauthorized usb:1-1 transport_id:2\n\n";
        let devices = parse_devices(output);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].serial, "emulator-5554");
        assert_eq!(devices[0].model, "sdk gphone64 arm64");
        assert!(devices[0].is_emulator);
        assert_eq!(devices[1].state, "unauthorized");
        assert_eq!(devices[1].model, "");
        assert!(!devices[1].is_emulator);
    }

    #[test]
    fn no_devices_is_an_empty_list() {
        assert!(parse_devices("List of devices attached\n\n").is_empty());
    }

    #[test]
    fn unset_proxy_values_are_empty() {
        assert_eq!(normalize_proxy("null\n"), "");
        assert_eq!(normalize_proxy(":0"), "");
        assert_eq!(normalize_proxy("localhost:9090\n"), "localhost:9090");
    }

    #[test]
    fn odd_serials_are_rejected() {
        assert!(check_serial("emulator-5554").is_ok());
        assert!(check_serial("192.168.1.5:5555").is_ok());
        assert!(check_serial("x; rm -rf /").is_err());
        assert!(check_serial("").is_err());
    }
}
