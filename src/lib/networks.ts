import type { Network } from './types';
import { THIS_MACHINE } from './platform';

/** A network's short name: its kind, or its interface when it is none of the usual ones. */
export function networkName(network: Network): string {
  switch (network.kind) {
    case 'wifi':
      return 'Wi-Fi';
    case 'ethernet':
      return 'Ethernet';
    case 'bridge':
      return 'Bridge';
    case 'vpn':
      return 'VPN';
    default:
      return network.interface || 'Network';
  }
}

/**
 * The network a phone is most likely on, to recommend: the first one (the engine ranks
 * them) when it is a Wi-Fi or wired network with an address it was given. Null when no
 * address is a safe bet, such as only a VPN or a self-assigned 169.254 address.
 */
export function recommendedNetwork(networks: Network[]): Network | null {
  const first = networks[0];
  if (!first || (first.kind !== 'wifi' && first.kind !== 'ethernet') || first.ip.startsWith('169.254.')) return null;
  return first;
}

/** Who can scan a code that holds the network's address, for the line under the choice. Null is an address typed by hand. */
export function scanHint(network: Network | null): string {
  if (!network) return `Type ${THIS_MACHINE}'s address on the network the device is on.`;
  switch (network.kind) {
    case 'wifi':
      return `Scan with a device on the same Wi-Fi as ${THIS_MACHINE}.`;
    case 'ethernet':
      return `Scan with a device on the same local network as ${THIS_MACHINE}.`;
    case 'bridge':
      return `Scan with a device connected through ${network.label}.`;
    case 'vpn':
      return 'Only a device on the same VPN reaches this address. A phone on Wi-Fi usually does not.';
    default:
      return `Scan with a device on the ${network.interface} network.`;
  }
}
