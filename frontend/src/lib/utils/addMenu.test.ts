import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addMenuItems, toAddAction } from './addMenu';

const enabled = (canCreate: boolean, canUpload: boolean) =>
	addMenuItems(canCreate, canUpload, false)
		.filter((item) => !item.separator && !item.disabled)
		.map((item) => item.id);

test('Add location stays available where nothing else can be added', () => {
	assert.deepEqual(enabled(false, false), ['add-location']);
	assert.deepEqual(enabled(true, true), [
		'new-folder',
		'new-file',
		'upload-files',
		'upload-folder',
		'add-location'
	]);
	assert.equal(toAddAction('add-location'), 'add-location');
	assert.equal(toAddAction('add-somewhere'), undefined);
});

test('a desktop window has no Add location', () => {
	const previous = globalThis.document;
	Object.assign(globalThis, {
		document: {
			querySelector: (selector: string) => (selector.includes('boxbox-desktop') ? {} : null)
		}
	});
	try {
		const ids = addMenuItems(false, false, false).map((item) => item.id);
		assert.equal(ids.includes('add-location'), false);
		assert.equal(ids.at(-1), 'upload-folder');
	} finally {
		Object.assign(globalThis, { document: previous });
	}
});
