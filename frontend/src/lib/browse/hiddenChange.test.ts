import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { FileInfo } from '#lib/api/files.js';
import { isHidden } from './hidden';
import { hiddenChange } from './hiddenChange';

function item(name: string, listed = false): FileInfo {
	const file: FileInfo = {
		name,
		path: `media/${name}`,
		size: 1,
		isDir: false,
		modTime: '2026-12-01T00:00:00Z',
		permissions: '-rw-r--r--'
	};
	if (listed) file.hidden = true;
	return file;
}

const names = (items: readonly FileInfo[]) => items.map((entry) => entry.name);

test('a dot name or a .hidden listing hides an item', () => {
	assert.equal(isHidden(item('.profile')), true);
	assert.equal(isHidden(item('notes.txt', true)), true);
	assert.equal(isHidden(item('notes.txt')), false);
});

test('Hide changes the shown items while any is selected, else Unhide the listed ones', () => {
	const mixed = hiddenChange([item('a'), item('b', true), item('.c')]);
	assert.equal(mixed.kind, 'hide');
	assert.deepEqual(names(mixed.items), ['a']);

	const hidden = hiddenChange([item('b', true), item('.c'), item('.d', true)]);
	assert.equal(hidden.kind, 'unhide');
	// A dot name stays hidden whatever .hidden says, so Unhide leaves it alone.
	assert.deepEqual(names(hidden.items), ['b']);

	const dotted = hiddenChange([item('.c')]);
	assert.deepEqual([dotted.kind, dotted.items], ['unhide', []]);
});

test('a search result inside a hidden folder is hidden with it, and Unhide leaves it', () => {
	const inside: FileInfo = { ...item('report.txt'), insideHidden: true };
	assert.equal(isHidden(inside), true);
	// Listed in its own folder's .hidden too, it stays hidden however that list changes.
	const listed: FileInfo = { ...item('report.txt', true), insideHidden: true };
	assert.deepEqual(hiddenChange([listed]), { kind: 'unhide', items: [] });
});
