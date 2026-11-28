import { describe, expect, it } from 'vitest';
import type { ExposedPort } from '../../lib/types';
import { exposeProblem, freePort, normalizeExpose, parseHost, reachLine, reachOf, rowLine } from './exposeParts';

const rule = (patch: Partial<ExposedPort> = {}): ExposedPort => ({
  id: 'a',
  name: 'Untitled',
  enabled: true,
  localPort: 4000,
  remoteHost: 'api.shop.test',
  remotePort: 443,
  preserveHost: false,
  forceSsl: false,
  targetHeader: '',
  targets: [],
  anyDomain: false,
  pairedOnly: false,
  ...patch,
});

describe('parseHost', () => {
  it('takes the host and port out of a pasted URL', () => {
    expect(parseHost('https://stage.example.com:8443/v1/users', 443)).toEqual({ host: 'stage.example.com', port: 8443 });
    expect(parseHost(' stage.example.com ', 80)).toEqual({ host: 'stage.example.com', port: 80 });
  });
});

describe('reach', () => {
  it('reads the mode from the rule', () => {
    expect(reachOf(rule({ anyDomain: true, targets: [{ name: 'x', host: 'y', port: 1 }] }))).toBe('any');
    expect(reachOf(rule({ targets: [{ name: 'x', host: 'y', port: 1 }] }))).toBe('several');
    expect(reachOf(rule())).toBe('one');
  });

  it('describes a port as the list does', () => {
    expect(rowLine(rule({ anyDomain: true, pairedOnly: true }))).toBe('any host · paired only');
    expect(reachLine(rule({ targets: [{ name: 'a', host: 'b.test', port: 443 }, { name: 'c', host: 'd.test', port: 443 }, { name: '', host: '', port: 443 }] }))).toBe('api.shop.test + 2 by header');
    expect(reachLine(rule({ remoteHost: 'legacy.shop.test', remotePort: 8080 }))).toBe('legacy.shop.test:8080');
  });
});

describe('exposeProblem', () => {
  it('refuses the proxy port and a port another one listens on', () => {
    expect(exposeProblem(rule({ localPort: 9090 }), [], 9090)).toMatch(/proxy itself/);
    expect(exposeProblem(rule(), [rule({ id: 'b' })], 9090)).toMatch(/already listens on 4000/);
    expect(exposeProblem(rule(), [rule({ id: 'b', enabled: false })], 9090)).toBeNull();
    expect(exposeProblem(rule({ localPort: 0 }), [], 9090)).toMatch(/between 1 and 65535/);
  });

  it('needs a host unless the port reaches any host', () => {
    expect(exposeProblem(rule({ remoteHost: '' }), [], 9090)).toBe('Enter the remote host');
    expect(exposeProblem(rule({ remoteHost: '', anyDomain: true }), [], 9090)).toBeNull();
  });

  it('checks the domain table', () => {
    expect(exposeProblem(rule({ targets: [{ name: 'x', host: '', port: 443 }] }), [], 9090)).toBe('Every extra domain needs a host');
    expect(exposeProblem(rule({ targets: [{ name: 'API.shop.test', host: 'b.test', port: 443 }] }), [], 9090)).toMatch(/used twice/);
    expect(exposeProblem(rule({ targetHeader: 'X Bad' }), [], 9090)).toMatch(/header name/);
  });
});

describe('normalizeExpose', () => {
  it('drops empty rows and switches fixed-server settings off for any host', () => {
    expect(normalizeExpose(rule({ targets: [{ name: '', host: '', port: 443 }, { name: ' s ', host: 'http://s.test:81/x', port: 443 }] })).targets).toEqual([{ name: 's', host: 's.test', port: 81 }]);
    const any = normalizeExpose(rule({ anyDomain: true, preserveHost: true, forceSsl: true }));
    expect([any.preserveHost, any.forceSsl]).toEqual([false, false]);
  });
});

describe('freePort', () => {
  it('skips the proxy port and ports in use', () => {
    expect(freePort([rule({ localPort: 8888 })], 8889)).toBe(8890);
  });
});
