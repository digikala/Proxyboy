//! The networks this Mac is on, so a device can be told which address reaches it.
//!
//! The interface that carries outbound traffic is not always the one a phone can reach:
//! with a VPN up it is the tunnel, while the phone is on the Wi-Fi. So every IPv4
//! interface is listed, named, and ranked with the local networks first.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

use serde::Serialize;

/// One address of this Mac on one network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub ip: String,
    /// The interface's own name, such as `en0` or `utun6`.
    pub interface: String,
    /// What macOS calls the interface, such as "Wi-Fi" or "Thunderbolt Bridge", or the kind when it has no name.
    pub label: String,
    pub kind: NetworkKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkKind {
    Wifi,
    Ethernet,
    Bridge,
    Vpn,
    Other,
}

impl NetworkKind {
    /// Local networks first: a phone on the same Wi-Fi or LAN reaches those. A VPN
    /// address is reachable only from the same VPN, so it comes last.
    fn rank(self) -> u8 {
        match self {
            NetworkKind::Wifi | NetworkKind::Ethernet => 0,
            NetworkKind::Bridge => 1,
            NetworkKind::Other => 2,
            NetworkKind::Vpn => 3,
        }
    }
}

/// An IPv4 address of an interface that is up.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    ip: Ipv4Addr,
    interface: String,
    point_to_point: bool,
    /// The kind, when the system says it outright (Windows does). Otherwise it is worked
    /// out from the interface's name.
    known: Option<NetworkKind>,
}

/// This Mac's addresses on every network it is on, best for a device first.
pub fn networks() -> Vec<Network> {
    let mut found = interfaces();
    let route = route_address();
    // Without a way to list interfaces, the route's address is still worth showing.
    if found.is_empty() {
        if let Some(ip) = route {
            found.push(Found {
                ip,
                interface: String::new(),
                point_to_point: false,
                known: None,
            });
        }
    }
    let ports = hardware_ports(&found);
    rank(found, route, &ports)
}

fn rank(
    found: Vec<Found>,
    route: Option<Ipv4Addr>,
    ports: &HashMap<String, String>,
) -> Vec<Network> {
    let mut listed: Vec<(usize, Found, NetworkKind, String)> = found
        .into_iter()
        .enumerate()
        .map(|(index, found)| {
            let (kind, label) = match found.known {
                // The interface's name is already the one the system shows ("Wi-Fi", "Ethernet 2").
                Some(kind) => (kind, found.interface.clone()),
                None => classify(
                    &found.interface,
                    found.point_to_point,
                    ports.get(&found.interface).map(String::as_str),
                ),
            };
            (index, found, kind, label)
        })
        .collect();
    // A self-assigned address (169.254.x.x) means the network gave none, so it goes last.
    // Among local networks the one macOS routes through comes first, then Wi-Fi, where phones are.
    listed.sort_by_key(|(index, found, kind, _)| {
        (
            found.ip.is_link_local(),
            kind.rank(),
            Some(found.ip) != route,
            *kind != NetworkKind::Wifi,
            *index,
        )
    });
    listed.dedup_by(|a, b| a.1.ip == b.1.ip);
    listed
        .into_iter()
        .map(|(_, found, kind, label)| Network {
            ip: found.ip.to_string(),
            interface: found.interface,
            label,
            kind,
        })
        .collect()
}

/// The kind of an interface, and what to call it. `port` is macOS's name for it, when it has one.
fn classify(interface: &str, point_to_point: bool, port: Option<&str>) -> (NetworkKind, String) {
    const TUNNELS: [&str; 7] = ["utun", "ipsec", "ppp", "tun", "tap", "wg", "gif"];
    if point_to_point || TUNNELS.iter().any(|prefix| interface.starts_with(prefix)) {
        return (NetworkKind::Vpn, "VPN".into());
    }
    if let Some(port) = port {
        let kind = if port.contains("Wi-Fi") || port.contains("AirPort") {
            NetworkKind::Wifi
        } else if interface.starts_with("bridge") || port.contains("Bridge") {
            NetworkKind::Bridge
        } else if interface.starts_with("en") || interface.starts_with("eth") {
            NetworkKind::Ethernet
        } else {
            NetworkKind::Other
        };
        return (kind, port.to_string());
    }
    if interface.starts_with("bridge") {
        (NetworkKind::Bridge, "Bridge".into())
    } else if interface.starts_with("wl") {
        (NetworkKind::Wifi, "Wi-Fi".into())
    } else if interface.starts_with("en") || interface.starts_with("eth") {
        (NetworkKind::Ethernet, "Ethernet".into())
    } else {
        (NetworkKind::Other, interface.to_string())
    }
}

/// The address of the interface used for outbound traffic. Connecting a UDP socket
/// selects a route without sending anything.
fn route_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

#[cfg(unix)]
fn interfaces() -> Vec<Found> {
    use std::ffi::CStr;

    let mut found = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: on success getifaddrs points `list` at a linked list that stays valid
    // until freeifaddrs, which is called once below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return found;
    }
    let mut cursor = list;
    while !cursor.is_null() {
        // SAFETY: `cursor` is a node of the list, which is still allocated.
        let entry = unsafe { &*cursor };
        cursor = entry.ifa_next;
        let flags = entry.ifa_flags as libc::c_int;
        let up = flags & libc::IFF_UP != 0 && flags & libc::IFF_RUNNING != 0;
        if !up || flags & libc::IFF_LOOPBACK != 0 || entry.ifa_addr.is_null() {
            continue;
        }
        // SAFETY: `ifa_addr` is non-null, and an AF_INET address is a sockaddr_in.
        let ip = unsafe {
            if (*entry.ifa_addr).sa_family as libc::c_int != libc::AF_INET {
                continue;
            }
            Ipv4Addr::from(u32::from_be(
                (*(entry.ifa_addr as *const libc::sockaddr_in))
                    .sin_addr
                    .s_addr,
            ))
        };
        // SAFETY: `ifa_name` is a NUL-terminated string owned by the list.
        let interface = unsafe { CStr::from_ptr(entry.ifa_name) }
            .to_string_lossy()
            .into_owned();
        found.push(Found {
            ip,
            interface,
            point_to_point: flags & libc::IFF_POINTOPOINT != 0,
            known: None,
        });
    }
    // SAFETY: `list` came from getifaddrs and is freed once.
    unsafe { libc::freeifaddrs(list) };
    found
}

#[cfg(windows)]
fn interfaces() -> Vec<Found> {
    crate::windows::adapters()
        .into_iter()
        .map(|adapter| {
            let kind = windows_kind(adapter.if_type, &adapter.name);
            Found {
                ip: adapter.ip,
                interface: adapter.name,
                point_to_point: kind == NetworkKind::Vpn,
                known: Some(kind),
            }
        })
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn interfaces() -> Vec<Found> {
    Vec::new()
}

/// The kind of a Windows adapter, from its interface type and the name Windows shows.
/// VPN clients often install an adapter that calls itself Ethernet, so the name is
/// checked too, as is Hyper-V's and WSL's virtual switch ("vEthernet (WSL)").
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn windows_kind(if_type: u32, name: &str) -> NetworkKind {
    const WIFI: u32 = 71;
    const ETHERNET: u32 = 6;
    const PPP: u32 = 23;
    const TUNNEL: u32 = 131;
    const VPN_NAMES: [&str; 8] = [
        "vpn",
        "wireguard",
        "tailscale",
        "openvpn",
        "zerotier",
        "tap-",
        "wintun",
        "anyconnect",
    ];
    let lower = name.to_ascii_lowercase();
    if matches!(if_type, PPP | TUNNEL) || VPN_NAMES.iter().any(|vpn| lower.contains(vpn)) {
        NetworkKind::Vpn
    } else if lower.starts_with("vethernet") || lower.contains("bridge") {
        NetworkKind::Bridge
    } else if if_type == WIFI {
        NetworkKind::Wifi
    } else if if_type == ETHERNET {
        NetworkKind::Ethernet
    } else {
        NetworkKind::Other
    }
}

/// macOS's names for the interfaces ("Wi-Fi", "Thunderbolt Bridge"), which tell Wi-Fi
/// from Ethernet: both are `en` something. Asking takes a process, so the answer is kept
/// and asked again only when an interface it does not know shows up, such as an adapter
/// plugged in since.
#[cfg(target_os = "macos")]
fn hardware_ports(found: &[Found]) -> HashMap<String, String> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    static KNOWN: Mutex<Option<(Instant, HashMap<String, String>)>> = Mutex::new(None);
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let unknown = |ports: &HashMap<String, String>| {
        found
            .iter()
            .any(|f| f.interface.starts_with("en") && !ports.contains_key(&f.interface))
    };
    let stale = match &*known {
        None => true,
        Some((asked, ports)) => unknown(ports) && asked.elapsed() > Duration::from_secs(30),
    };
    if stale {
        let output = std::process::Command::new("/usr/sbin/networksetup")
            .arg("-listallhardwareports")
            .output();
        let ports = output
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_ports(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();
        *known = Some((Instant::now(), ports));
    }
    known
        .as_ref()
        .map(|(_, ports)| ports.clone())
        .unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn hardware_ports(_found: &[Found]) -> HashMap<String, String> {
    HashMap::new()
}

/// Reads `networksetup -listallhardwareports`: pairs of "Hardware Port: Wi-Fi" and "Device: en0".
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn parse_ports(text: &str) -> HashMap<String, String> {
    let mut ports = HashMap::new();
    let mut port = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("Hardware Port:") {
            port = Some(name.trim().to_string());
        } else if let Some(device) = line.strip_prefix("Device:") {
            if let Some(name) = port.take() {
                ports.insert(device.trim().to_string(), name);
            }
        }
    }
    ports
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(ip: &str, interface: &str) -> Found {
        Found {
            ip: ip.parse().unwrap(),
            interface: interface.into(),
            point_to_point: interface.starts_with("utun"),
            known: None,
        }
    }

    fn ports() -> HashMap<String, String> {
        parse_ports(
            "\nHardware Port: Ethernet Adapter (en4)\nDevice: en4\nEthernet Address: 8a:6d:a8:f3:a0:45\n\n\
             Hardware Port: Thunderbolt Bridge\nDevice: bridge0\nEthernet Address: 36:88:1d:60:18:40\n\n\
             Hardware Port: Wi-Fi\nDevice: en0\nEthernet Address: 80:a9:97:2f:f7:9e\n\nVLAN Configurations\n===================\n",
        )
    }

    fn summary(networks: &[Network]) -> Vec<(&str, NetworkKind, &str)> {
        networks
            .iter()
            .map(|n| (n.ip.as_str(), n.kind, n.label.as_str()))
            .collect()
    }

    #[test]
    fn hardware_ports_map_each_device_to_its_name() {
        let ports = ports();
        assert_eq!(ports.get("en0").map(String::as_str), Some("Wi-Fi"));
        assert_eq!(
            ports.get("en4").map(String::as_str),
            Some("Ethernet Adapter (en4)")
        );
        assert_eq!(ports.len(), 3);
    }

    #[test]
    fn the_wifi_address_comes_before_the_vpn_that_carries_the_traffic() {
        let listed = rank(
            vec![
                found("10.250.230.10", "utun6"),
                found("192.168.1.196", "en0"),
            ],
            Some("10.250.230.10".parse().unwrap()),
            &ports(),
        );
        assert_eq!(
            summary(&listed),
            vec![
                ("192.168.1.196", NetworkKind::Wifi, "Wi-Fi"),
                ("10.250.230.10", NetworkKind::Vpn, "VPN")
            ]
        );
    }

    #[test]
    fn the_routed_local_network_comes_first_then_wifi() {
        let interfaces = vec![found("192.168.1.196", "en0"), found("10.0.0.5", "en4")];
        let routed_wired = rank(
            interfaces.clone(),
            Some("10.0.0.5".parse().unwrap()),
            &ports(),
        );
        assert_eq!(
            summary(&routed_wired)[0],
            ("10.0.0.5", NetworkKind::Ethernet, "Ethernet Adapter (en4)")
        );
        let behind_vpn = rank(interfaces, Some("10.8.0.2".parse().unwrap()), &ports());
        assert_eq!(summary(&behind_vpn)[0].0, "192.168.1.196");
    }

    #[test]
    fn self_assigned_addresses_go_last_and_bridges_before_vpns() {
        let listed = rank(
            vec![
                found("169.254.10.2", "en0"),
                found("10.8.0.2", "utun3"),
                found("192.168.2.1", "bridge100"),
            ],
            None,
            &ports(),
        );
        assert_eq!(
            summary(&listed),
            vec![
                ("192.168.2.1", NetworkKind::Bridge, "Bridge"),
                ("10.8.0.2", NetworkKind::Vpn, "VPN"),
                ("169.254.10.2", NetworkKind::Wifi, "Wi-Fi")
            ]
        );
    }

    #[test]
    fn interfaces_without_a_macos_name_are_named_by_their_prefix() {
        assert_eq!(
            classify("wlan0", false, None),
            (NetworkKind::Wifi, "Wi-Fi".into())
        );
        assert_eq!(
            classify("eth0", false, None),
            (NetworkKind::Ethernet, "Ethernet".into())
        );
        assert_eq!(
            classify("vmnet8", false, None),
            (NetworkKind::Other, "vmnet8".into())
        );
        assert_eq!(
            classify("ppp0", true, None),
            (NetworkKind::Vpn, "VPN".into())
        );
    }

    #[test]
    fn windows_adapters_are_sorted_by_type_and_name() {
        assert_eq!(windows_kind(71, "Wi-Fi"), NetworkKind::Wifi);
        assert_eq!(windows_kind(6, "Ethernet 2"), NetworkKind::Ethernet);
        assert_eq!(windows_kind(6, "vEthernet (WSL)"), NetworkKind::Bridge);
        assert_eq!(windows_kind(6, "OpenVPN TAP-Windows6"), NetworkKind::Vpn);
        assert_eq!(windows_kind(53, "Tailscale"), NetworkKind::Vpn);
        assert_eq!(windows_kind(131, "Teredo"), NetworkKind::Vpn);
        assert_eq!(
            windows_kind(53, "Bluetooth Network Connection"),
            NetworkKind::Other
        );
    }

    #[test]
    fn a_known_kind_keeps_the_systems_name() {
        let wifi = Found {
            ip: "192.168.1.20".parse().unwrap(),
            interface: "Wi-Fi 2".into(),
            point_to_point: false,
            known: Some(NetworkKind::Wifi),
        };
        let listed = rank(vec![wifi], None, &HashMap::new());
        assert_eq!(
            (listed[0].kind, listed[0].label.as_str()),
            (NetworkKind::Wifi, "Wi-Fi 2")
        );
    }

    #[test]
    fn serialises_for_the_window() {
        let network = Network {
            ip: "192.168.1.196".into(),
            interface: "en0".into(),
            label: "Wi-Fi".into(),
            kind: NetworkKind::Wifi,
        };
        assert_eq!(
            serde_json::to_value(&network).unwrap(),
            serde_json::json!({ "ip": "192.168.1.196", "interface": "en0", "label": "Wi-Fi", "kind": "wifi" })
        );
    }
}
