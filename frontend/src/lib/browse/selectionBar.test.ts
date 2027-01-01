import assert from 'node:assert/strict';
import { test } from 'node:test';
import { clipboardHint, sameSelection, selectionButtons } from './selectionBar.js';

const enabled = (items: { path: string }[], readOnly = false) =>
	selectionButtons(items, readOnly)
		.filter((button) => !button.disabled)
		.map((button) => button.id);

test('one item can be shared; several cannot', () => {
	assert.deepEqual(enabled([{ path: 'media/a' }]), [
		'share',
		'add-to-shelf',
		'copy',
		'cut',
		'delete'
	]);
	assert.deepEqual(enabled([{ path: 'media/a' }, { path: 'media/b' }]), [
		'add-to-shelf',
		'copy',
		'cut',
		'delete'
	]);
});

test('a read-only location still copies, shelves and shares', () => {
	assert.deepEqual(enabled([{ path: 'media/a' }], true), ['share', 'add-to-shelf', 'copy']);
});

test('the clipboard hint counts the items', () => {
	assert.equal(clipboardHint('copy', 1), 'Copied 1 item. Open a folder, then tap + and Paste.');
	assert.equal(clipboardHint('cut', 3), 'Cut 3 items. Open a folder, then tap + and Paste.');
});

test('a selection changed while a command waited is not the one it took', () => {
	const a = { path: 'media/a' };
	const b = { path: 'media/b' };
	assert.equal(sameSelection([a, b], [{ ...b }, { ...a }]), true, 'a reload keeps it the same');
	assert.equal(sameSelection([a], [a, b]), false);
	assert.equal(sameSelection([a, b], [a]), false);
});
