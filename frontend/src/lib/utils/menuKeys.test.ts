import assert from 'node:assert/strict';
import { test } from 'node:test';
import { menuKeyTarget } from './menuKeys';

test('arrow keys reach every row of a submenu and wrap, Home and End jump to its ends', () => {
	const visited = [0];
	for (let step = 0; step < 3; step++)
		visited.push(menuKeyTarget('ArrowDown', visited.at(-1) ?? 0, 3) ?? -1);
	assert.deepEqual(visited, [0, 1, 2, 0]);
	assert.equal(menuKeyTarget('ArrowUp', 0, 3), 2);
	assert.equal(menuKeyTarget('ArrowUp', 2, 3), 1);
	assert.equal(menuKeyTarget('Home', 2, 3), 0);
	assert.equal(menuKeyTarget('End', 0, 3), 2);
	assert.equal(menuKeyTarget('a', 0, 3), null);
	assert.equal(menuKeyTarget('ArrowDown', 0, 0), null);
});
