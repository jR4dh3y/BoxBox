import assert from 'node:assert/strict';
import { test } from 'node:test';
import { getFileShortcut } from './fileShortcuts';

test('the file and folder shortcuts open the corresponding name prompt', () => {
	for (const ctrlKey of [true, false]) {
		const modifiers = { ctrlKey, metaKey: !ctrlKey, shiftKey: true, altKey: false };
		assert.equal(getFileShortcut({ ...modifiers, key: 'N' }), 'new-folder');
		assert.equal(getFileShortcut({ ...modifiers, key: 'E' }), 'new-file');
		assert.equal(getFileShortcut({ ...modifiers, key: 'E', altKey: true }), null);
		assert.equal(getFileShortcut({ ...modifiers, key: 'e', shiftKey: false }), null);
	}
});
