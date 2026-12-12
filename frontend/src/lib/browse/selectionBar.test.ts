import assert from 'node:assert/strict';
import { test } from 'node:test';
import { clipboardHint, selectionButtons } from './selectionBar.js';

const enabled = (items: { path: string }[], readOnly = false) =>
	selectionButtons(items, readOnly)
		.filter((button) => !button.disabled)
		.map((button) => button.id);

test('one item can be shared; several cannot', () => {
	assert.deepEqual(enabled([{ path: 'media/a' }]), ['share', 'copy', 'cut', 'delete']);
	assert.deepEqual(enabled([{ path: 'media/a' }, { path: 'media/b' }]), ['copy', 'cut', 'delete']);
});

test('a read-only location still copies and shares', () => {
	assert.deepEqual(enabled([{ path: 'media/a' }], true), ['share', 'copy']);
});

test('the clipboard hint counts the items', () => {
	assert.equal(clipboardHint('copy', 1), 'Copied 1 item. Open a folder, then tap + and Paste.');
	assert.equal(clipboardHint('cut', 3), 'Cut 3 items. Open a folder, then tap + and Paste.');
});
