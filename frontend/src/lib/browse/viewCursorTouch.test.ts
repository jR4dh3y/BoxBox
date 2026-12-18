import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { FileInfo } from '#lib/api/files.js';
import { ViewCursor } from './viewCursor.svelte.js';

const file = (name: string): FileInfo => ({
	name,
	path: `home/${name}`,
	size: 0,
	isDir: false,
	modTime: '',
	permissions: ''
});

function touchCursor() {
	const items = ['a', 'b', 'c'].map(file);
	let selected: ReadonlySet<string> = new Set();
	const cursor = new ViewCursor(() => ({
		items,
		selectedPaths: selected,
		onSelectionChange: (paths) => (selected = paths)
	}));
	return { items, cursor, selected: () => [...selected].sort() };
}

test('a tap opens until a long press starts selecting', () => {
	const { items, cursor, selected } = touchCursor();
	const [a, b] = items;
	assert.equal(cursor.tap(a), 'open');
	assert.deepEqual(selected(), []);

	cursor.hold(a);
	assert.deepEqual(selected(), ['home/a']);
	assert.equal(cursor.tap(b), 'picked');
	assert.deepEqual(selected(), ['home/a', 'home/b']);
	// Holding a picked item keeps it picked.
	cursor.hold(b);
	assert.deepEqual(selected(), ['home/a', 'home/b']);

	cursor.tap(a);
	cursor.tap(b);
	assert.deepEqual(selected(), []);
	assert.equal(cursor.tap(a), 'open', 'unpicking the last item ends selection');
});

test('a touch menu acts on the selection only when it holds the item', () => {
	const { items, cursor } = touchCursor();
	const [a, b, c] = items;
	cursor.hold(a);
	cursor.tap(b);
	assert.deepEqual(cursor.menuTargets(b), [a, b]);
	assert.deepEqual(cursor.menuTargets(c), [c]);
});

test('a selection the view does not show leaves taps opening', () => {
	const a = file('a');
	const b = file('b');
	// A search shows only b, and a, picked before it, stays selected out of view.
	const cursor = new ViewCursor(() => ({ items: [b], selectedPaths: new Set([a.path]) }));
	assert.equal(cursor.selecting, false);
	assert.equal(cursor.tap(b), 'open');
});
