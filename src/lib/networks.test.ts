import { describe, expect, it } from 'vitest';
import { networkName, recommendedNetwork, scanHint } from './networks';
import type { Network } from './types';

const wifi: Network = { ip: '192.168.1.196', interface: 'en0', label: 'Wi-Fi', kind: 'wifi' };
const vpn: Network = { ip: '10.250.230.10', interface: 'utun6', label: 'VPN', kind: 'vpn' };

describe('networks', () => {
  it('names a network by its kind, or by its interface', () => {
    expect(networkName(wifi)).toBe('Wi-Fi');
    expect(networkName(vpn)).toBe('VPN');
    expect(networkName({ ip: '172.16.0.1', interface: 'vmnet8', label: 'vmnet8', kind: 'other' })).toBe('vmnet8');
  });

  it('recommends the first local network, never a VPN or a self-assigned address', () => {
    expect(recommendedNetwork([wifi, vpn])).toBe(wifi);
    expect(recommendedNetwork([vpn])).toBeNull();
    expect(recommendedNetwork([{ ...wifi, ip: '169.254.3.4' }])).toBeNull();
    expect(recommendedNetwork([])).toBeNull();
  });

  it('warns that a VPN address is out of reach of a phone on Wi-Fi', () => {
    expect(scanHint(wifi)).toMatch(/same Wi-Fi/);
    expect(scanHint(vpn)).toMatch(/same VPN/);
    expect(scanHint(null)).toMatch(/Type/);
  });
});
