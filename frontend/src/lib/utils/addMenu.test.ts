import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addMenuItems, toAddAction } from './addMenu';

const enabled = (canCreate: boolean, canUpload: boolean) =>
	addMenuItems(canCreate, canUpload, false)
		.filter((item) => !item.separator && !item.disabled)
		.map((item) => item.id);

test('only folder actions are available from the web toolbar', () => {
	assert.deepEqual(enabled(false, false), []);
	assert.deepEqual(enabled(true, true), [
		'new-folder',
		'new-file',
		'upload-files',
		'upload-folder'
	]);
	assert.equal(toAddAction('add-location'), undefined);
	assert.equal(toAddAction('upload-folder'), 'upload-folder');
});
