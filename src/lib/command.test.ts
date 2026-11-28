import { describe, expect, it } from 'vitest';
import { VERBS, completeWord, matchingVerbs, nextStep, parseCommand, storedPattern, withSlotValue } from './command';

const cmd = (input: string) => parseCommand(input).command;

describe('VERBS', () => {
  it('lists the verbs in order', () => {
    expect(VERBS.map((v) => v.verb)).toEqual(['capture', 'find', 'mock', 'redirect', 'script', 'expose', 'pair', 'diff', 'trace', 'connect', 'skip', 'delegate', 'settings', 'theme', 'layout', 'sources', 'follow', 'update']);
  });
  it('uses the corrected syntax for trace and connect', () => {
    expect(VERBS.find((v) => v.verb === 'trace')!.syntax).toBe('trace [text]');
    expect(VERBS.find((v) => v.verb === 'connect')!.syntax).toBe('connect mac | android | ios | agents');
  });
});

describe('capture', () => {
  it('shows, pauses, resumes, clears', () => {
    expect(cmd('capture')).toEqual({ kind: 'capture', action: 'show' });
    expect(cmd('capture pause')).toEqual({ kind: 'capture', action: 'pause' });
    expect(cmd('capture resume')).toEqual({ kind: 'capture', action: 'resume' });
    expect(cmd('capture clear')).toEqual({ kind: 'capture', action: 'clear' });
  });
  it('names the choices for a bad word', () => {
    const p = parseCommand('capture stop');
    expect(p.command).toBeNull();
    expect(p.problem).toContain('pause, resume or clear');
  });
});

describe('find, jump and the fallback', () => {
  it('find with and without text', () => {
    expect(cmd('find')).toEqual({ kind: 'find', text: '' });
    expect(cmd('find  hello world ')).toEqual({ kind: 'find', text: 'hello world' });
  });
  it('a bare number jumps', () => {
    expect(cmd('238')).toEqual({ kind: 'jump', id: 238 });
    expect(cmd('#238')).toEqual({ kind: 'jump', id: 238 });
  });
  it('zero is not a flow, so it searches', () => {
    expect(cmd('0')).toEqual({ kind: 'find', text: '0' });
  });
  it('any other first word searches the whole input', () => {
    expect(cmd('  api.shop.test/v1  ')).toEqual({ kind: 'find', text: 'api.shop.test/v1' });
    expect(cmd('238 foo')).toEqual({ kind: 'find', text: '238 foo' });
  });
  it('empty input is nothing', () => {
    expect(cmd('')).toBeNull();
    expect(cmd('   ')).toBeNull();
  });
  it('a partly typed verb has no verb and falls back to find', () => {
    const p = parseCommand('stu');
    expect(p.verb).toBeNull();
    expect(p.command).toEqual({ kind: 'find', text: 'stu' });
    expect(p.rest).toBe('stu');
    expect(p.current).toBe(-1);
  });
  it('find a -> b is left alone', () => {
    const p = parseCommand('find a -> b');
    expect(p.text).toBe('find a -> b');
    expect(p.command).toEqual({ kind: 'find', text: 'a -> b' });
  });
});

describe('mock', () => {
  it('bare', () => expect(cmd('mock')).toEqual({ kind: 'mock', url: null, path: null }));
  it('with a url', () => expect(cmd('mock api.x/y')).toEqual({ kind: 'mock', url: 'api.x/y', path: null }));
  it('with a url and a path with spaces', () => {
    expect(cmd('mock api.x/y → ~/My Mocks/a.json')).toEqual({ kind: 'mock', url: 'api.x/y', path: '~/My Mocks/a.json' });
  });
  it('an arrow with nothing after is not whole', () => {
    const p = parseCommand('mock api.x/y →');
    expect(p.command).toBeNull();
    expect(p.problem).toBeNull();
  });
  it('slots and current at each stage', () => {
    let p = parseCommand('mock ');
    expect(p.verb).toBe('mock');
    expect(p.slots.map((s) => s.label)).toEqual(['url', 'file | folder']);
    expect(p.slots.map((s) => s.arrow)).toEqual([false, true]);
    expect(p.slots[0].question).toBe('which requests?');
    expect(p.current).toBe(0);
    expect(p.slots[0].value).toBe('');
    p = parseCommand('mock api.x/y');
    expect(p.current).toBe(0);
    expect(p.slots[0].value).toBe('api.x/y');
    p = parseCommand('mock api.x/y → ');
    expect(p.current).toBe(1);
    expect(p.slots[1].value).toBe('');
    expect(p.command).toBeNull();
    p = parseCommand('mock api.x/y → file.json');
    expect(p.current).toBe(1);
    expect(p.slots[0].value).toBe('api.x/y');
    expect(p.slots[1].value).toBe('file.json');
    expect(p.slots[1].kind).toBe('path');
  });
});

describe('redirect', () => {
  it('bare opens redirects', () => expect(cmd('redirect')).toEqual({ kind: 'redirect', url: null, to: null }));
  it('a url alone is not whole, and nextStep adds the arrow', () => {
    expect(cmd('redirect api.test/v1/*')).toBeNull();
    expect(nextStep('redirect api.test/v1/*')).toBe('redirect api.test/v1/* → ');
  });
  it('keeps the target as typed', () => {
    expect(cmd('redirect a.test → localhost:3000')).toEqual({ kind: 'redirect', url: 'a.test', to: 'localhost:3000' });
    expect(cmd('redirect a.test → https://b.test/x?y=1')).toEqual({ kind: 'redirect', url: 'a.test', to: 'https://b.test/x?y=1' });
  });
  it('slots', () => {
    const p = parseCommand('redirect a.test → b');
    expect(p.slots.map((s) => [s.label, s.kind, s.arrow])).toEqual([['url', 'url', false], ['host', 'target', true]]);
  });
});

describe('script', () => {
  it('bare and with url', () => {
    expect(cmd('script')).toEqual({ kind: 'script', url: null });
    expect(cmd('script api.test/*')).toEqual({ kind: 'script', url: 'api.test/*' });
  });
});

describe('expose', () => {
  it('bare', () => expect(cmd('expose')).toEqual({ kind: 'expose', port: null, host: null, hostPort: null }));
  it('a port alone is not whole; nextStep adds the arrow', () => {
    expect(cmd('expose 8888')).toBeNull();
    expect(nextStep('expose 8888')).toBe('expose 8888 → ');
  });
  it('any', () => expect(cmd('expose 8888 → any')).toEqual({ kind: 'expose', port: 8888, host: null, hostPort: null }));
  it('host and host:port', () => {
    expect(cmd('expose 8888 → api.test')).toEqual({ kind: 'expose', port: 8888, host: 'api.test', hostPort: null });
    expect(cmd('expose 8888 → api.test:8443')).toEqual({ kind: 'expose', port: 8888, host: 'api.test', hostPort: 8443 });
  });
  it('slots carry the any choice', () => {
    const p = parseCommand('expose 80 → ');
    expect(p.slots.map((s) => s.label)).toEqual(['port', 'host | any']);
    expect(p.slots[1].choices).toEqual(['any']);
    expect(p.slots[1].kind).toBe('host');
    expect(p.current).toBe(1);
  });
  it('a bad port is a problem', () => {
    for (const bad of ['expose abc', 'expose 0', 'expose 70000', 'expose 80.5', 'expose abc → any']) {
      const p = parseCommand(bad);
      expect(p.command, bad).toBeNull();
      expect(p.problem, bad).toBe('A port is a number from 1 to 65535');
    }
    expect(parseCommand('expose 80 → h:99999').problem).toContain('port');
  });
});

describe('pair', () => {
  it('bare and with port', () => {
    expect(cmd('pair')).toEqual({ kind: 'pair', port: null });
    expect(cmd('pair 8080')).toEqual({ kind: 'pair', port: 8080 });
  });
  it('bad port', () => {
    const p = parseCommand('pair 99999');
    expect(p.command).toBeNull();
    expect(p.problem).toMatch(/port/);
  });
  it('the port is optional', () => expect(parseCommand('pair ').slots[0].optional).toBe(true));
});

describe('diff', () => {
  it('bare', () => expect(cmd('diff')).toEqual({ kind: 'diff', a: null, b: null }));
  it('one flow is not whole', () => {
    expect(cmd('diff 12')).toBeNull();
    expect(nextStep('diff 12')).toBe('diff 12 ');
  });
  it('two flows, # optional', () => {
    expect(cmd('diff 12 13')).toEqual({ kind: 'diff', a: 12, b: 13 });
    expect(cmd('diff #12 #13')).toEqual({ kind: 'diff', a: 12, b: 13 });
    expect(cmd('diff #12 13')).toEqual({ kind: 'diff', a: 12, b: 13 });
  });
  it('current moves on after a space', () => {
    expect(parseCommand('diff 12').current).toBe(0);
    expect(parseCommand('diff 12 ').current).toBe(1);
    expect(parseCommand('diff 12 13').slots.map((s) => s.value)).toEqual(['12', '13']);
  });
  it('bad numbers and extra words are problems', () => {
    expect(parseCommand('diff x').problem).toMatch(/flow/);
    expect(parseCommand('diff 0 1').problem).toMatch(/flow/);
    expect(parseCommand('diff 1 2 3').problem).not.toBeNull();
    expect(parseCommand('diff 1 2 3').command).toBeNull();
  });
});

describe('trace, connect, skip', () => {
  it('trace', () => {
    expect(cmd('trace')).toEqual({ kind: 'trace', text: '' });
    expect(cmd('trace checkout flow')).toEqual({ kind: 'trace', text: 'checkout flow' });
  });
  it('connect', () => {
    expect(cmd('connect')).toEqual({ kind: 'connect', card: null });
    for (const c of ['mac', 'android', 'ios', 'agents']) expect(cmd(`connect ${c}`)).toEqual({ kind: 'connect', card: c });
    // On Windows the card of this machine is called "pc".
    expect(cmd('connect pc')).toEqual({ kind: 'connect', card: 'mac' });
  });
  it('connect with a bad word names the choices', () => {
    const p = parseCommand('connect windows');
    expect(p.command).toBeNull();
    expect(p.problem).toBe('connect takes mac, android, ios or agents');
  });
  it('skip', () => {
    expect(cmd('skip')).toEqual({ kind: 'skip', host: null });
    expect(cmd('skip bank.test')).toEqual({ kind: 'skip', host: 'bank.test' });
  });
});

describe('delegate, follow, theme, layout', () => {
  it('delegate', () => {
    expect(cmd('delegate on')).toEqual({ kind: 'delegate', on: true });
    expect(cmd('delegate off')).toEqual({ kind: 'delegate', on: false });
    expect(cmd('delegate')).toBeNull();
    expect(parseCommand('delegate').problem).toBeNull();
  });
  it('follow', () => {
    expect(cmd('follow on')).toEqual({ kind: 'follow', on: true });
    expect(cmd('follow off')).toEqual({ kind: 'follow', on: false });
    expect(cmd('follow')).toBeNull();
  });
  it('theme', () => {
    for (const t of ['dark', 'light', 'dim', 'contrast', 'paper', 'tide', 'system']) expect(cmd(`theme ${t}`)).toEqual({ kind: 'theme', theme: t });
    expect(cmd('theme')).toBeNull();
    expect(parseCommand('theme blue').problem).toBe('theme takes dark, light, dim, contrast, paper, tide or system');
  });
  it('layout', () => {
    for (const l of ['right', 'bottom', 'hidden']) expect(cmd(`layout ${l}`)).toEqual({ kind: 'layout', layout: l });
    expect(cmd('layout')).toBeNull();
    expect(parseCommand('layout left').problem).toContain('right, bottom or hidden');
  });
  it('choice slots', () => {
    const p = parseCommand('theme ');
    expect(p.slots).toHaveLength(1);
    expect(p.slots[0].kind).toBe('choice');
    expect(p.slots[0].choices).toEqual(['dark', 'light', 'dim', 'contrast', 'paper', 'tide', 'system']);
    expect(p.slots[0].label).toBe('dark | light | dim | contrast | paper | tide | system');
  });
});

describe('settings, sources, update', () => {
  it('are whole and take no slots', () => {
    for (const v of ['settings', 'sources', 'update']) {
      const p = parseCommand(v);
      expect(p.command).toEqual({ kind: v });
      expect(p.slots).toEqual([]);
      expect(p.current).toBe(-1);
    }
  });
  it('extra words are a problem', () => {
    const p = parseCommand('settings foo');
    expect(p.command).toBeNull();
    expect(p.problem).toMatch(/nothing more/);
  });
});

describe('arrows and case', () => {
  const want = { kind: 'mock', url: 'a.test', path: 'f.json' };
  it('accepts ->, >, to and →', () => {
    for (const input of ['mock a.test -> f.json', 'mock a.test->f.json', 'mock a.test > f.json', 'mock a.test>f.json', 'mock a.test to f.json', 'mock a.test → f.json']) {
      const p = parseCommand(input);
      expect(p.command, input).toEqual(want);
      expect(p.text, input).toBe('mock a.test → f.json');
    }
  });
  it('keeps the trailing space after the arrow', () => {
    expect(parseCommand('mock a.test -> ').text).toBe('mock a.test → ');
    expect(parseCommand('mock a.test ->').text).toBe('mock a.test → ');
    expect(parseCommand('mock a.test to ').text).toBe('mock a.test → ');
  });
  it('to without spaces around it is not an arrow', () => {
    expect(parseCommand('mock api.to/x').text).toBe('mock api.to/x');
    expect(parseCommand('mock a.test to').command).toEqual({ kind: 'mock', url: 'a.test to', path: null });
  });
  it('only the first arrow is replaced; an existing → leaves the input as is', () => {
    expect(parseCommand('mock a -> b -> c').text).toBe('mock a → b -> c');
    expect(parseCommand('mock a → b -> c').text).toBe('mock a → b -> c');
  });
  it('works for redirect and expose, not for others', () => {
    expect(parseCommand('redirect a > b').text).toBe('redirect a → b');
    expect(parseCommand('expose 80 to any').text).toBe('expose 80 → any');
    expect(parseCommand('script a -> b').text).toBe('script a -> b');
    expect(parseCommand('trace a to b').text).toBe('trace a to b');
  });
  it('verbs and fixed words are case-insensitive; values are kept', () => {
    expect(cmd('MOCK Api.X/Y -> File.JSON')).toEqual({ kind: 'mock', url: 'Api.X/Y', path: 'File.JSON' });
    expect(cmd('Capture PAUSE')).toEqual({ kind: 'capture', action: 'pause' });
    expect(cmd('Theme Dark')).toEqual({ kind: 'theme', theme: 'dark' });
    expect(cmd('expose 80 → ANY')).toEqual({ kind: 'expose', port: 80, host: null, hostPort: null });
    expect(parseCommand('Mock x').verb).toBe('mock');
  });
});

describe('verb, rest, current', () => {
  it('a bare verb is complete', () => {
    const p = parseCommand('mock');
    expect(p.verb).toBe('mock');
    expect(p.rest).toBe('');
    expect(p.current).toBe(0);
  });
  it('rest is after the verb and its space', () => {
    expect(parseCommand('find hello').rest).toBe('hello');
    expect(parseCommand('theme dark').rest).toBe('dark');
  });
  it('no slots means current -1', () => {
    expect(parseCommand('settings').current).toBe(-1);
    expect(parseCommand('hello').current).toBe(-1);
  });
});

describe('matchingVerbs', () => {
  it('all for empty input', () => {
    expect(matchingVerbs('')).toHaveLength(VERBS.length);
    expect(matchingVerbs('  ')).toHaveLength(VERBS.length);
  });
  it('by prefix, case-insensitive', () => {
    expect(matchingVerbs('mo').map((v) => v.verb)).toEqual(['mock']);
    expect(matchingVerbs('S').map((v) => v.verb)).toEqual(['script', 'skip', 'settings', 'sources']);
  });
  it('empty once a verb is complete or nothing matches', () => {
    expect(matchingVerbs('mock')).toEqual([]);
    expect(matchingVerbs('mock ')).toEqual([]);
    expect(matchingVerbs('mock x')).toEqual([]);
    expect(matchingVerbs('zzz')).toEqual([]);
  });
});

describe('completeWord', () => {
  it('completes a verb, first in VERBS order', () => {
    expect(completeWord('mo')).toBe('mock ');
    expect(completeWord('m')).toBe('mock ');
    expect(completeWord('Th')).toBe('theme ');
    expect(completeWord('re')).toBe('redirect ');
  });
  it('not for a whole verb, no match, empty or a multi-word input', () => {
    expect(completeWord('mock')).toBeNull();
    expect(completeWord('zzz')).toBeNull();
    expect(completeWord('')).toBeNull();
    expect(completeWord('mock a')).toBeNull();
  });
  it('completes the word of a choice slot', () => {
    expect(completeWord('theme da')).toBe('theme dark');
    expect(completeWord('theme t')).toBe('theme tide');
    expect(completeWord('layout b')).toBe('layout bottom');
    expect(completeWord('connect an')).toBe('connect android');
    expect(completeWord('delegate o')).toBeNull();
    expect(completeWord('capture pa')).toBe('capture pause');
  });
  it('not when the prefix is ambiguous, empty, whole or followed by a space', () => {
    expect(completeWord('delegate o')).toBeNull();
    expect(completeWord('theme ')).toBeNull();
    expect(completeWord('theme d')).toBeNull();
    expect(completeWord('theme dark')).toBeNull();
    expect(completeWord('theme d ')).toBeNull();
    expect(completeWord('theme x')).toBeNull();
  });
  it('completes any in expose, but nothing in other slots', () => {
    expect(completeWord('expose 80 → an')).toBe('expose 80 → any');
    expect(completeWord('expose 80 -> an')).toBe('expose 80 → any');
    expect(completeWord('expose 80 → h')).toBeNull();
    expect(completeWord('expose 80')).toBeNull();
    expect(completeWord('find th')).toBeNull();
  });
});

describe('nextStep', () => {
  it('moves to the next slot', () => {
    expect(nextStep('mock api.x/y')).toBe('mock api.x/y → ');
    expect(nextStep('redirect api.x/y')).toBe('redirect api.x/y → ');
    expect(nextStep('redirect api.x/y ->')).toBeNull();
  });
  it('null when the current slot is empty or there is no next slot', () => {
    expect(nextStep('redirect')).toBeNull();
    expect(nextStep('redirect ')).toBeNull();
    expect(nextStep('redirect a → ')).toBeNull();
    expect(nextStep('redirect a → b')).toBeNull();
    expect(nextStep('find x')).toBeNull();
    expect(nextStep('hello')).toBeNull();
    expect(nextStep('diff 1 2')).toBeNull();
  });
  it('null on a problem', () => expect(nextStep('expose abc')).toBeNull());
});

describe('withSlotValue', () => {
  it('replaces the url and keeps later slots', () => {
    expect(withSlotValue('mock api.sh → x.json', 0, 'https://api.shop.test/v1/a*')).toBe('mock https://api.shop.test/v1/a* → x.json');
  });
  it('ends with the value when later slots are empty', () => {
    expect(withSlotValue('mock api', 0, 'https://a.test/*')).toBe('mock https://a.test/*');
    expect(withSlotValue('mock ', 0, 'a.test/*')).toBe('mock a.test/*');
    expect(withSlotValue('mock', 0, 'a.test/*')).toBe('mock a.test/*');
    expect(withSlotValue('mock api → ', 0, 'a.test/*')).toBe('mock a.test/*');
  });
  it('replaces the second slot', () => {
    expect(withSlotValue('mock a.test → old', 1, 'new.json')).toBe('mock a.test → new.json');
    expect(withSlotValue('redirect a.test → ', 1, 'b.test')).toBe('redirect a.test → b.test');
  });
  it('works for single-slot verbs and diff', () => {
    expect(withSlotValue('script ap', 0, 'api.test/*')).toBe('script api.test/*');
    expect(withSlotValue('diff 1 2', 0, '9')).toBe('diff 9 2');
    expect(withSlotValue('diff 1 ', 1, '2')).toBe('diff 1 2');
  });
  it('leaves input without a verb or a slot unchanged', () => {
    expect(withSlotValue('hello', 0, 'x')).toBe('hello');
    expect(withSlotValue('settings', 0, 'x')).toBe('settings');
    expect(withSlotValue('mock a', 5, 'x')).toBe('mock a');
  });
});

describe('storedPattern', () => {
  it('adds *:// to a bare pattern', () => {
    expect(storedPattern('api.test/v1/*')).toBe('*://api.test/v1/*');
    expect(storedPattern('  api.test  ')).toBe('*://api.test');
  });
  it('keeps a scheme', () => {
    for (const u of ['http://a.test/x', 'https://a.test/x', 'ws://a.test', 'wss://a.test', '*://a.test/*']) expect(storedPattern(u)).toBe(u);
    expect(storedPattern(' https://a.test ')).toBe('https://a.test');
  });
});

describe('never throws', () => {
  const odd = ['', ' ', '   ', '→', '->', '>', ' to ', 'mock →', 'mock ->', 'mock > > >', 'expose → → →', 'diff   ', 'diff # #', '#', '###', 'mock \t\n x', '\u0000', '💥 mock', 'x'.repeat(100000), `mock ${'a '.repeat(5000)}→ ${'b '.repeat(5000)}`, 'expose ' + '9'.repeat(5000), 'diff ' + '1'.repeat(400) + ' 2', 'theme   \t'];
  it('parses, completes and steps through everything', () => {
    for (const input of odd) {
      expect(() => {
        parseCommand(input);
        matchingVerbs(input);
        completeWord(input);
        nextStep(input);
        withSlotValue(input, 0, 'v');
        withSlotValue(input, 1, 'v');
        storedPattern(input);
      }, JSON.stringify(input.slice(0, 20))).not.toThrow();
    }
  });
  it('only an arrow is not a command', () => {
    expect(cmd('mock →')).toBeNull();
    expect(cmd('expose →')).toBeNull();
  });
});
