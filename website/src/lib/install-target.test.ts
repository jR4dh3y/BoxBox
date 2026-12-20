import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installTarget } from './install-target';

test('Linux defaults to Arch while Windows and unsupported systems stay distinct', () => {
  for (const [agent, target] of [
    ['Windows NT 10.0; Win64', 'windows'],
    ['Ubuntu; Linux x86_64', 'arch'],
    ['Debian/12', 'arch'],
    ['Fedora; Linux x86_64', 'arch'],
    ['CachyOS Linux', 'arch'],
    ['Arch Linux', 'arch'],
    ['Manjaro Linux', 'arch'],
    ['Linux aarch64', 'arch'],
    ['X11; Linux x86_64', 'arch'],
    ['Linux; Android 14', 'choose'],
    ['Macintosh; Intel Mac OS X', 'choose'],
    ['', 'choose'],
  ])
    assert.equal(installTarget(agent), target);
});
