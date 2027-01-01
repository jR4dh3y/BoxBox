import { describe, it, beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import { shelfStore } from './shelf.svelte.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';
import { executeShelfTransfer } from '#lib/browse/shelfTransfer.js';

describe('shelfStore', () => {
	beforeEach(() => {
		browseRequests.startSession();
		shelfStore.resetForIdentitySwitch();
	});

	it('deduplicates items by identity and path', () => {
		const added1 = shelfStore.add(
			[
				{
					name: 'beach.jpg',
					path: 'Media/Photos/beach.jpg',
					size: 120,
					isDir: false,
					modTime: '',
					permissions: ''
				},
				{
					name: 'beach.jpg',
					path: 'Media/Photos/beach.jpg',
					size: 120,
					isDir: false,
					modTime: '',
					permissions: ''
				}
			],
			'mira'
		);
		assert.equal(added1, 1);
		assert.equal(shelfStore.count, 1);
		assert.equal(shelfStore.items[0].sourceFolder, 'Media/Photos');

		const added2 = shelfStore.add(
			[
				{
					name: 'beach.jpg',
					path: 'Media/Photos/beach.jpg',
					size: 120,
					isDir: false,
					modTime: '',
					permissions: ''
				}
			],
			'mira'
		);
		assert.equal(added2, 0);
		assert.equal(shelfStore.count, 1);
	});

	it('clears completely on identity switch', () => {
		shelfStore.add(
			[
				{
					name: 'notes.txt',
					path: 'Projects/notes.txt',
					size: 10,
					isDir: false,
					modTime: '',
					permissions: ''
				}
			],
			'mira'
		);
		shelfStore.open = true;
		shelfStore.resetForIdentitySwitch();
		assert.equal(shelfStore.count, 0);
		assert.equal(shelfStore.open, false);
	});

	it('retains items with error when destination is read-only or moving a folder into itself', async () => {
		shelfStore.add(
			[
				{
					name: 'Photos',
					path: 'Media/Photos',
					size: 0,
					isDir: true,
					modTime: '',
					permissions: ''
				}
			],
			'mira'
		);
		const roRes = await executeShelfTransfer('copy', 'Archive', true);
		assert.equal(roRes.succeeded, 0);
		assert.equal(roRes.failed, 1);
		assert.equal(shelfStore.count, 1);
		assert.match(shelfStore.items[0].error ?? '', /read-only/i);

		const selfRes = await executeShelfTransfer('move', 'Media/Photos/Sub', false);
		assert.equal(selfRes.succeeded, 0);
		assert.equal(selfRes.failed, 1);
		assert.equal(shelfStore.count, 1);
		assert.match(selfRes.errors[0] ?? '', /into itself/i);
	});
});
