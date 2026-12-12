import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isActiveUpload, uploadHeader, uploadRow } from './uploadStatus';

const MB = 1024 * 1024;
const base = { totalSize: 100 * MB, preparedSize: 0, uploadedSize: 0, percentage: 0 };

test('preparing shows bytes read instead of a stuck 0%', () => {
	assert.deepEqual(uploadRow({ ...base, status: 'preparing', preparedSize: 40 * MB }), {
		label: 'Preparing upload 40%',
		percent: 40,
		detail: '40 MB of 100 MB read'
	});
});

test('uploading reports bytes sent', () => {
	assert.deepEqual(
		uploadRow({
			...base,
			status: 'uploading',
			preparedSize: 100 * MB,
			uploadedSize: 25 * MB,
			percentage: 25
		}),
		{ label: 'Uploading 25%', percent: 25, detail: '25 MB of 100 MB sent' }
	);
});

test('an empty file is fully prepared at once', () => {
	assert.equal(uploadRow({ ...base, totalSize: 0, status: 'preparing' }).percent, 100);
});

test('preparing counts as active and names the phase in the header', () => {
	assert.equal(isActiveUpload('preparing'), true);
	assert.equal(uploadHeader([{ status: 'preparing' }]), 'Preparing upload');
	assert.equal(uploadHeader([{ status: 'uploading' }]), 'Uploading 1 file');
	assert.equal(uploadHeader([{ status: 'preparing' }, { status: 'complete' }]), 'Uploading 1 of 2');
});
