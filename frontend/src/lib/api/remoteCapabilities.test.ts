import assert from 'node:assert/strict';
import { test } from 'node:test';
import { getFileContextMenuItems } from '../utils/fileContextMenu';

test('read-only menus disable mutations while keeping copy and inspection available', () => {
	const items = [
		{
			name: 'notes.txt',
			path: 'media/notes.txt',
			isDir: false,
			size: 1,
			modTime: '',
			permissions: ''
		}
	];
	for (const selection of [[], items]) {
		const menu = getFileContextMenuItems({
			items: selection,
			canPaste: true,
			canCreate: true,
			readOnly: true
		});
		for (const action of [
			'new-file',
			'new-folder',
			'cut',
			'paste',
			'rename',
			'delete',
			'compress',
			'create-link'
		]) {
			const item = menu.find((item) => item.id === action);
			if (item) assert.equal(item.disabled, true, `${action} must not offer a read-only mutation`);
		}
		for (const action of ['copy', 'properties']) {
			const item = menu.find((item) => item.id === action);
			if (item) assert.notEqual(item.disabled, true);
		}
	}
});

test('a server selection can be compressed or linked from its menu', () => {
	const items = ['a.txt', 'photos'].map((name) => ({
		name,
		path: `media/${name}`,
		isDir: name === 'photos',
		size: 1,
		modTime: '',
		permissions: ''
	}));
	const menu = getFileContextMenuItems({ items, canPaste: false, canCreate: true });
	for (const action of ['compress', 'create-link']) {
		const item = menu.find((item) => item.id === action);
		assert.ok(item && !item.disabled, `${action} must be offered for several items`);
	}
});
