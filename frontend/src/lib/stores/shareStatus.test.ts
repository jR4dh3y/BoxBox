import assert from 'node:assert/strict';
import { afterEach, describe, test } from 'node:test';
import type { ShareRecord } from '#lib/api/shares.js';
import { shareStatusStore } from './shareStatus.svelte';

const realFetch = globalThis.fetch;
const realWindow = globalThis.window;

function shareRecord(path: string, expiresAt?: string): ShareRecord {
	return {
		id: `${path}:${expiresAt ?? 'never'}`,
		token: 'tok',
		url: '/s/tok',
		fileName: path.split('/').at(-1) ?? path,
		path,
		isFolder: false,
		permissions: {
			view: true,
			download: true,
			upload: false,
			delete: false,
			manage: false,
			canReplace: false
		},
		maxUploadBytes: 0,
		createdAt: '2026-12-01T00:00:00Z',
		expiresAt,
		deleteOnExpiry: false
	};
}

function serveShares(shares: ShareRecord[]) {
	Object.assign(globalThis, {
		window: { location: { origin: 'http://localhost' } },
		fetch: async () => Response.json({ shares })
	});
}

function sleep(ms: number): Promise<void> {
	return new Promise((resolve) => setTimeout(resolve, ms));
}

afterEach(() => {
	shareStatusStore.reset();
	Object.assign(globalThis, { fetch: realFetch, window: realWindow });
});

describe('shareStatusStore', () => {
	test('recomputes cached status as each link expires at the earliest deadline', async () => {
		const soon = new Date(Date.now() + 40).toISOString();
		const later = new Date(Date.now() + 110).toISOString();
		serveShares([shareRecord('media/a.mp4', soon), shareRecord('media/a.mp4', later)]);

		shareStatusStore.refresh('media');
		await sleep(15);
		assert.deepEqual(shareStatusStore.get('media/a.mp4'), { links: 2, expiresAt: later });

		await sleep(50);
		assert.deepEqual(shareStatusStore.get('media/a.mp4'), { links: 1, expiresAt: later });

		await sleep(80);
		assert.equal(shareStatusStore.get('media/a.mp4'), undefined);
	});

	test('keeps non-expiring links active after a coexisting expiring link ends', async () => {
		const soon = new Date(Date.now() + 40).toISOString();
		serveShares([
			shareRecord('media/b.mp4', soon),
			shareRecord('media/b.mp4', '0001-01-01T00:00:00Z')
		]);

		shareStatusStore.refresh('media');
		await sleep(15);
		assert.deepEqual(shareStatusStore.get('media/b.mp4'), { links: 2, expiresAt: null });

		await sleep(50);
		assert.deepEqual(shareStatusStore.get('media/b.mp4'), { links: 1, expiresAt: null });
	});
});
