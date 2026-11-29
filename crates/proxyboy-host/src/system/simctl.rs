//! iOS simulators, through `xcrun simctl`.

use super::run;
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IosSimulator {
    pub udid: String,
    pub name: String,
    pub runtime: String,
}

/// iOS simulators exist only on a Mac, so elsewhere the list is empty.
#[cfg(not(target_os = "macos"))]
pub async fn list_booted() -> Result<Vec<IosSimulator>, String> {
    Ok(Vec::new())
}

#[cfg(target_os = "macos")]
pub async fn list_booted() -> Result<Vec<IosSimulator>, String> {
    let json = run(
        "/usr/bin/xcrun",
        ["simctl", "list", "devices", "booted", "--json"],
        Duration::from_secs(20),
    )
    .await?;
    parse_devices(&json)
}

pub async fn install_root_cert(udid: &str, cert: &Path) -> Result<(), String> {
    if cfg!(not(target_os = "macos")) {
        return Err("iOS simulators run only on a Mac".to_string());
    }
    if !udid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err("Invalid simulator id".to_string());
    }
    let cert = cert.to_string_lossy();
    run(
        "/usr/bin/xcrun",
        ["simctl", "keychain", udid, "add-root-cert", cert.as_ref()],
        Duration::from_secs(30),
    )
    .await
    .map(|_| ())
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn parse_devices(json: &str) -> Result<Vec<IosSimulator>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("Unexpected simctl output: {e}"))?;
    let mut simulators = Vec::new();
    for (runtime, devices) in value["devices"].as_object().into_iter().flatten() {
        for device in devices.as_array().into_iter().flatten() {
            if device["state"] != "Booted" {
                continue;
            }
            if let (Some(udid), Some(name)) = (device["udid"].as_str(), device["name"].as_str()) {
                simulators.push(IosSimulator {
                    udid: udid.to_string(),
                    name: name.to_string(),
                    runtime: runtime_name(runtime),
                });
            }
        }
    }
    simulators.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(simulators)
}

/// "com.apple.CoreSimulator.SimRuntime.iOS-18-5" → "iOS 18.5"
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn runtime_name(identifier: &str) -> String {
    let short = identifier.rsplit('.').next().unwrap_or(identifier);
    match short.split_once('-') {
        Some((platform, version)) => format!("{platform} {}", version.replace('-', ".")),
        None => short.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_booted_devices_with_readable_runtimes() {
        let json = r#"{"devices":{
            "com.apple.CoreSimulator.SimRuntime.iOS-18-5":[
                {"udid":"AAAA-1111","name":"iPhone 16","state":"Booted","isAvailable":true},
                {"udid":"BBBB-2222","name":"iPhone 15","state":"Shutdown","isAvailable":true}],
            "com.apple.CoreSimulator.SimRuntime.iOS-27-0":[]}}"#;
        assert_eq!(
            parse_devices(json).unwrap(),
            vec![IosSimulator {
                udid: "AAAA-1111".into(),
                name: "iPhone 16".into(),
                runtime: "iOS 18.5".into()
            }]
        );
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(parse_devices("not json").is_err());
        assert_eq!(parse_devices("{}").unwrap(), vec![]);
    }
}
