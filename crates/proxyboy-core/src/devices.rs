//! Devices allowed to use exposed ports that are limited to paired devices.
//!
//! A device pairs by asking for the pair page with the secret token, which it gets from
//! the QR code the app shows. From then on its address is let through. This keeps other
//! people on the same network off the port; it is not strong authentication, because
//! the token and every request travel over plain HTTP and a device is known only by its
//! address.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

/// Longest device name kept; longer ones are cut.
const MAX_NAME_CHARS: usize = 64;
/// When the list is full the device paired longest ago makes room.
const MAX_DEVICES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub ip: IpAddr,
    /// What the device called itself when it paired. May be empty.
    #[serde(default)]
    pub name: String,
    /// Milliseconds since the Unix epoch.
    #[serde(default)]
    pub paired_at: u64,
}

/// The token and the paired devices: the saved form and what the UI shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceList {
    pub token: String,
    pub devices: Vec<Device>,
}

pub struct DeviceAccess {
    state: RwLock<DeviceList>,
    /// Counts changes, so whoever saves the list knows when to.
    changed: watch::Sender<u64>,
}

impl Default for DeviceAccess {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceAccess {
    /// Starts with a fresh token and no devices.
    pub fn new() -> Self {
        Self {
            state: RwLock::new(DeviceList {
                token: new_token(),
                devices: Vec::new(),
            }),
            changed: watch::channel(0).0,
        }
    }

    /// Puts back a saved list. A list saved without a token keeps the fresh one.
    pub fn restore(&self, saved: DeviceList) {
        self.change(|list| {
            if !saved.token.trim().is_empty() {
                list.token = saved.token;
            }
            list.devices = saved.devices;
        });
    }

    pub fn snapshot(&self) -> DeviceList {
        self.state.read().unwrap().clone()
    }

    /// Yields whenever the token or the devices change.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// This Mac is always let through; that covers emulators, simulators and `adb reverse`.
    pub fn allows(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        ip.is_loopback()
            || self
                .state
                .read()
                .unwrap()
                .devices
                .iter()
                .any(|device| device.ip == ip)
    }

    /// Pairs the device at `ip` if it knows the token. Pairing again renames the device.
    pub fn pair(&self, token: &str, ip: IpAddr, name: &str) -> Result<Device, String> {
        if token.is_empty() || token != self.state.read().unwrap().token {
            return Err("This pairing code is not valid any more. Show the QR code in Proxyboy again and scan it.".into());
        }
        let ip = ip.to_canonical();
        let device = Device {
            ip,
            name: name.trim().chars().take(MAX_NAME_CHARS).collect(),
            paired_at: now_ms(),
        };
        // Nothing to remember for this Mac: it is allowed anyway.
        if !ip.is_loopback() {
            self.change(|list| {
                list.devices.retain(|known| known.ip != ip);
                list.devices.push(device.clone());
                if list.devices.len() > MAX_DEVICES {
                    list.devices.remove(0);
                }
            });
        }
        Ok(device)
    }

    /// Takes a device off the list. False when it was not on it.
    pub fn remove(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        if !self
            .state
            .read()
            .unwrap()
            .devices
            .iter()
            .any(|device| device.ip == ip)
        {
            return false;
        }
        self.change(|list| list.devices.retain(|device| device.ip != ip));
        true
    }

    /// Replaces the token, so a QR code shown earlier stops working. Paired devices stay.
    pub fn reset_token(&self) -> String {
        let token = new_token();
        self.change(|list| list.token = token.clone());
        token
    }

    fn change(&self, edit: impl FnOnce(&mut DeviceList)) {
        edit(&mut self.state.write().unwrap());
        // Unlike `send`, this also counts when nobody is listening yet.
        self.changed.send_modify(|count| *count += 1);
    }
}

/// 128 random bits, in letters that need no escaping in a URL.
pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    let provider = hudsucker::rustls::crypto::aws_lc_rs::default_provider();
    provider
        .secure_random
        .fill(&mut bytes)
        .expect("the system's random number source works");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn only_the_right_token_pairs() {
        let access = DeviceAccess::new();
        let token = access.snapshot().token;
        assert_eq!(token.len(), 22, "16 bytes in base64 without padding");

        assert!(!access.allows(ip("192.168.1.44")));
        assert!(access.pair("wrong", ip("192.168.1.44"), "Pixel").is_err());
        assert!(access.pair("", ip("192.168.1.44"), "Pixel").is_err());
        assert!(!access.allows(ip("192.168.1.44")));

        let device = access
            .pair(&token, ip("192.168.1.44"), "  Pixel 8  ")
            .unwrap();
        assert_eq!(device.name, "Pixel 8");
        assert!(device.paired_at > 0);
        assert!(access.allows(ip("192.168.1.44")));
        assert!(!access.allows(ip("192.168.1.45")));
    }

    #[test]
    fn pairing_again_updates_the_entry() {
        let access = DeviceAccess::new();
        let token = access.snapshot().token;
        access.pair(&token, ip("192.168.1.44"), "Pixel").unwrap();
        access
            .pair(&token, ip("192.168.1.44"), &"x".repeat(200))
            .unwrap();
        let devices = access.snapshot().devices;
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name.len(), MAX_NAME_CHARS);
    }

    #[test]
    fn loopback_needs_no_pairing() {
        let access = DeviceAccess::new();
        assert!(access.allows(ip("127.0.0.1")));
        assert!(access.allows(ip("::1")));
        // An IPv4 peer seen through an IPv6 socket is the same device.
        assert!(access.allows(ip("::ffff:127.0.0.1")));
        let token = access.snapshot().token;
        access.pair(&token, ip("127.0.0.1"), "this Mac").unwrap();
        assert!(
            access.snapshot().devices.is_empty(),
            "this Mac is not listed"
        );
    }

    #[test]
    fn removed_devices_are_refused() {
        let access = DeviceAccess::new();
        let token = access.snapshot().token;
        access.pair(&token, ip("192.168.1.44"), "").unwrap();
        assert!(access.remove(ip("192.168.1.44")));
        assert!(!access.allows(ip("192.168.1.44")));
        assert!(!access.remove(ip("192.168.1.44")));
    }

    #[test]
    fn a_new_token_keeps_the_devices() {
        let access = DeviceAccess::new();
        let old = access.snapshot().token;
        access.pair(&old, ip("192.168.1.44"), "").unwrap();
        let new = access.reset_token();
        assert_ne!(new, old);
        assert!(access.allows(ip("192.168.1.44")));
        assert!(access.pair(&old, ip("192.168.1.45"), "").is_err());
        assert!(access.pair(&new, ip("192.168.1.45"), "").is_ok());
    }

    #[test]
    fn an_empty_saved_token_is_replaced() {
        let access = DeviceAccess::new();
        let fresh = access.snapshot().token;
        access.restore(DeviceList {
            token: "  ".into(),
            devices: vec![Device {
                ip: ip("10.0.0.7"),
                name: "old".into(),
                paired_at: 1,
            }],
        });
        assert_eq!(access.snapshot().token, fresh);
        assert!(access.allows(ip("10.0.0.7")));

        access.restore(DeviceList {
            token: "saved".into(),
            devices: Vec::new(),
        });
        assert_eq!(access.snapshot().token, "saved");
        assert!(!access.allows(ip("10.0.0.7")));
    }

    #[test]
    fn changes_notify_subscribers() {
        let access = DeviceAccess::new();
        let mut changes = access.subscribe();
        assert!(!changes.has_changed().unwrap());
        let token = access.snapshot().token;
        access.pair(&token, ip("192.168.1.44"), "").unwrap();
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        // A failed attempt changes nothing.
        let _ = access.pair("wrong", ip("192.168.1.45"), "");
        assert!(!changes.has_changed().unwrap());
    }

    #[test]
    fn the_list_is_saved_in_the_ui_json_shape() {
        let list = DeviceList {
            token: "t".into(),
            devices: vec![Device {
                ip: ip("192.168.1.44"),
                name: "Pixel".into(),
                paired_at: 5,
            }],
        };
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(
            json,
            r#"{"token":"t","devices":[{"ip":"192.168.1.44","name":"Pixel","pairedAt":5}]}"#
        );
        assert_eq!(serde_json::from_str::<DeviceList>(&json).unwrap(), list);
        assert_eq!(
            serde_json::from_str::<DeviceList>("{}").unwrap(),
            DeviceList::default()
        );
    }
}
