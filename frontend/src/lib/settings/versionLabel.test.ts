import assert from 'node:assert/strict';
import { test } from 'node:test';
import { versionLabel } from './versionLabel';

test('reads describe output the way the desktop About does', () => {
	for (const [described, label] of [
		['v0.4.2', '0.4.2'],
		['v0.4.2-5-g7d06b2df', '0.4.2 (dev, 7d06b2df)'],
		['v0.4.2-5-g7d06b2df-dirty', '0.4.2 (dev, 7d06b2df, modified)'],
		['v0.4.2-dirty', '0.4.2 (modified)'],
		['v0.4.2-rc.1', '0.4.2-rc.1'],
		['v0.4.2-rc.1-3-gabc1234', '0.4.2-rc.1 (dev, abc1234)'],
		['7d06b2df', '7d06b2df'],
		['dev', 'dev']
	]) {
		assert.equal(versionLabel(described), label, described);
	}
});
