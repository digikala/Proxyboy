//! Turning Proxyboy into the macOS system HTTP/HTTPS proxy, and undoing it.
//!
//! The settings in place before enabling are written to a backup file. The file's
//! existence is the "enabled" flag, so a crash leaves enough behind to restore the
//! user's own settings on the next launch.
//!
//! Functions here block on `networksetup`; call them from a blocking task.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

const NETWORKSETUP: &str = "/usr/sbin/networksetup";
const CANCELLED: &str = "the password prompt was cancelled";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ProxySetting {
    enabled: bool,
    server: String,
    port: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ServiceBackup {
    service: String,
    web: ProxySetting,
    secure: ProxySetting,
}

pub fn is_enabled(backup_file: &Path) -> bool {
    backup_file.exists()
}

/// Routes HTTP and HTTPS of every active network service through `127.0.0.1:port`.
pub fn enable(backup_file: &Path, port: u16) -> Result<(), String> {
    let services = list_services()?;
    if services.is_empty() {
        return Err("No active network service found".to_string());
    }
    // Keep the first backup: enabling twice (say, after a port change) must not
    // overwrite the user's settings with ours.
    let created_backup = !backup_file.exists();
    if created_backup {
        let backup: Vec<ServiceBackup> = services
            .iter()
            .map(|service| ServiceBackup {
                service: service.clone(),
                web: read_proxy("-getwebproxy", service),
                secure: read_proxy("-getsecurewebproxy", service),
            })
            .collect();
        let json = serde_json::to_vec_pretty(&backup).map_err(|e| e.to_string())?;
        std::fs::write(backup_file, json)
            .map_err(|e| format!("Cannot save the current proxy settings: {e}"))?;
    }

    let port = port.to_string();
    let commands: Vec<Vec<String>> = services
        .iter()
        .flat_map(|service| {
            ["-setwebproxy", "-setsecurewebproxy"].map(|flag| {
                vec![
                    flag.to_string(),
                    service.clone(),
                    "127.0.0.1".to_string(),
                    port.clone(),
                ]
            })
        })
        .collect();
    let result = apply(&commands);
    if let Err(message) = &result {
        if message.contains(CANCELLED) {
            // A declined password prompt changed nothing, and restoring would prompt again.
            if created_backup {
                let _ = std::fs::remove_file(backup_file);
            }
        } else {
            // Some services may already point at us; put the old settings back.
            let _ = disable(backup_file);
        }
    }
    result
}

/// Puts back the settings saved by [`enable`]. Does nothing when not enabled.
pub fn disable(backup_file: &Path) -> Result<(), String> {
    let Ok(json) = std::fs::read(backup_file) else {
        return Ok(());
    };
    let backup: Vec<ServiceBackup> = serde_json::from_slice(&json).unwrap_or_default();
    let commands: Vec<Vec<String>> = backup.iter().flat_map(restore_commands).collect();
    let result = if commands.is_empty() {
        Ok(())
    } else {
        apply(&commands)
    };
    if result.is_ok() {
        let _ = std::fs::remove_file(backup_file);
    }
    result
}

fn restore_commands(backup: &ServiceBackup) -> Vec<Vec<String>> {
    let one = |set: &str, state: &str, setting: &ProxySetting| -> Vec<Vec<String>> {
        let mut commands = Vec::new();
        if !setting.server.is_empty() && setting.port != 0 {
            // Setting the server also switches the proxy on, so the state follows it.
            commands.push(vec![
                set.to_string(),
                backup.service.clone(),
                setting.server.clone(),
                setting.port.to_string(),
            ]);
        }
        commands.push(vec![
            state.to_string(),
            backup.service.clone(),
            if setting.enabled { "on" } else { "off" }.to_string(),
        ]);
        commands
    };
    let mut commands = one("-setwebproxy", "-setwebproxystate", &backup.web);
    commands.extend(one(
        "-setsecurewebproxy",
        "-setsecurewebproxystate",
        &backup.secure,
    ));
    commands
}

/// Runs the commands directly, falling back to one admin prompt when macOS demands it.
fn apply(commands: &[Vec<String>]) -> Result<(), String> {
    for (index, args) in commands.iter().enumerate() {
        match networksetup(args) {
            Ok(_) => {}
            Err(message) if message.contains("requires admin privileges") => {
                return apply_as_admin(&commands[index..])
            }
            Err(message) => return Err(message),
        }
    }
    Ok(())
}

fn apply_as_admin(commands: &[Vec<String>]) -> Result<(), String> {
    let script = commands
        .iter()
        .map(|args| {
            std::iter::once(NETWORKSETUP.to_string())
                .chain(args.iter().map(|a| shell_quote(a)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join(" && ");
    let apple_script = format!(
        "do shell script \"{}\" with administrator privileges",
        script.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &apple_script])
        .output()
        .map_err(|e| format!("Could not ask for administrator rights: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(if stderr.contains("User canceled") {
            format!("The system proxy was not changed: {CANCELLED}")
        } else {
            stderr.trim().to_string()
        })
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn networksetup(args: &[String]) -> Result<String, String> {
    let output = Command::new(NETWORKSETUP)
        .args(args)
        .output()
        .map_err(|e| format!("Could not run networksetup: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // networksetup reports some failures on stdout with a zero exit code.
    if output.status.success() && !stdout.contains("** Error") {
        Ok(stdout)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("{} {}", stdout.trim(), stderr.trim())
            .trim()
            .to_string())
    }
}

fn list_services() -> Result<Vec<String>, String> {
    networksetup(&["-listallnetworkservices".to_string()]).map(|output| parse_services(&output))
}

fn read_proxy(flag: &str, service: &str) -> ProxySetting {
    networksetup(&[flag.to_string(), service.to_string()])
        .map(|output| parse_proxy(&output))
        .unwrap_or_default()
}

/// Active services from `-listallnetworkservices`: the first line is a legend and
/// disabled services are prefixed with an asterisk.
fn parse_services(output: &str) -> Vec<String> {
    output
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('*'))
        .map(str::to_string)
        .collect()
}

fn parse_proxy(output: &str) -> ProxySetting {
    let mut setting = ProxySetting::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Enabled" => setting.enabled = value.eq_ignore_ascii_case("yes"),
            "Server" => setting.server = value.to_string(),
            "Port" => setting.port = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    setting
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_the_legend_and_disabled_services() {
        let output = "An asterisk (*) denotes that a network service is disabled.\nUSB 10/100/1000 LAN\nWi-Fi\n*Some VPN\n";
        assert_eq!(parse_services(output), vec!["USB 10/100/1000 LAN", "Wi-Fi"]);
    }

    #[test]
    fn reads_a_proxy_block() {
        let setting = parse_proxy(
            "Enabled: No\nServer: 127.0.0.1\nPort: 9099\nAuthenticated Proxy Enabled: 0\n",
        );
        assert_eq!(
            setting,
            ProxySetting {
                enabled: false,
                server: "127.0.0.1".into(),
                port: 9099
            }
        );
        assert!(parse_proxy("Enabled: Yes\nServer: proxy.corp.example\nPort: 8080\n").enabled);
        assert_eq!(
            parse_proxy("Enabled: No\nServer: \nPort: 0\n"),
            ProxySetting::default()
        );
    }

    #[test]
    fn restore_puts_back_server_then_state() {
        let backup = ServiceBackup {
            service: "Wi-Fi".into(),
            web: ProxySetting {
                enabled: false,
                server: "127.0.0.1".into(),
                port: 9099,
            },
            secure: ProxySetting::default(),
        };
        let commands = restore_commands(&backup);
        assert_eq!(
            commands,
            vec![
                vec!["-setwebproxy", "Wi-Fi", "127.0.0.1", "9099"],
                vec!["-setwebproxystate", "Wi-Fi", "off"],
                // No server was configured before, so only the switch is restored.
                vec!["-setsecurewebproxystate", "Wi-Fi", "off"],
            ]
        );
    }

    #[test]
    fn service_names_survive_shell_quoting() {
        assert_eq!(shell_quote("USB 10/100/1000 LAN"), "'USB 10/100/1000 LAN'");
        assert_eq!(shell_quote("Bob's iPhone"), "'Bob'\\''s iPhone'");
    }

    #[test]
    fn disable_without_a_backup_is_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("system-proxy.json");
        assert!(!is_enabled(&backup));
        assert_eq!(disable(&backup), Ok(()));
    }
}
