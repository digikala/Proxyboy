//! Names and hints for the networks of this machine. Ported from `src/lib/networks.ts`.

use proxyboy_core::{Network, NetworkKind};

use super::platform::THIS_MACHINE;

/// A network's short name: its kind, or its interface when it is none of the usual ones.
pub fn network_name(network: &Network) -> String {
    match network.kind {
        NetworkKind::Wifi => "Wi-Fi".into(),
        NetworkKind::Ethernet => "Ethernet".into(),
        NetworkKind::Bridge => "Bridge".into(),
        NetworkKind::Vpn => "VPN".into(),
        NetworkKind::Other => {
            if network.interface.is_empty() {
                "Network".into()
            } else {
                network.interface.clone()
            }
        }
    }
}

/// The network a phone is most likely on, to recommend: the first one (the engine ranks
/// them) when it is a Wi-Fi or wired network with an address it was given. None when no
/// address is a safe bet, such as only a VPN or a self-assigned 169.254 address.
pub fn recommended_network(networks: &[Network]) -> Option<&Network> {
    let first = networks.first()?;
    if !matches!(first.kind, NetworkKind::Wifi | NetworkKind::Ethernet)
        || first.ip.starts_with("169.254.")
    {
        return None;
    }
    Some(first)
}

/// Who can scan a code that holds the network's address, for the line under the choice.
/// None is an address typed by hand.
pub fn scan_hint(network: Option<&Network>) -> String {
    let Some(network) = network else {
        return format!("Type {THIS_MACHINE}'s address on the network the device is on.");
    };
    match network.kind {
        NetworkKind::Wifi => format!("Scan with a device on the same Wi-Fi as {THIS_MACHINE}."),
        NetworkKind::Ethernet => {
            format!("Scan with a device on the same local network as {THIS_MACHINE}.")
        }
        NetworkKind::Bridge => format!("Scan with a device connected through {}.", network.label),
        NetworkKind::Vpn => {
            "Only a device on the same VPN reaches this address. A phone on Wi-Fi usually does not."
                .into()
        }
        NetworkKind::Other => format!("Scan with a device on the {} network.", network.interface),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ip: &str, interface: &str, label: &str, kind: NetworkKind) -> Network {
        Network {
            ip: ip.into(),
            interface: interface.into(),
            label: label.into(),
            kind,
        }
    }

    fn wifi() -> Network {
        net("192.168.1.196", "en0", "Wi-Fi", NetworkKind::Wifi)
    }

    fn vpn() -> Network {
        net("10.250.230.10", "utun6", "VPN", NetworkKind::Vpn)
    }

    #[test]
    fn names_a_network_by_its_kind_or_by_its_interface() {
        assert_eq!(network_name(&wifi()), "Wi-Fi");
        assert_eq!(network_name(&vpn()), "VPN");
        assert_eq!(
            network_name(&net("172.16.0.1", "vmnet8", "vmnet8", NetworkKind::Other)),
            "vmnet8"
        );
    }

    #[test]
    fn recommends_the_first_local_network_never_a_vpn_or_a_self_assigned_address() {
        let both = [wifi(), vpn()];
        assert_eq!(recommended_network(&both), Some(&both[0]));
        assert_eq!(recommended_network(&[vpn()]), None);
        let mut linklocal = wifi();
        linklocal.ip = "169.254.3.4".into();
        assert_eq!(recommended_network(&[linklocal]), None);
        assert_eq!(recommended_network(&[]), None);
    }

    #[test]
    fn warns_that_a_vpn_address_is_out_of_reach_of_a_phone_on_wifi() {
        assert!(scan_hint(Some(&wifi())).contains("same Wi-Fi"));
        assert!(scan_hint(Some(&vpn())).contains("same VPN"));
        assert!(scan_hint(None).contains("Type"));
    }
}
