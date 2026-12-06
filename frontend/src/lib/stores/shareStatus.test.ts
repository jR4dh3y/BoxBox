import assert from 'node:assert/strict';
import { afterEach, describe, test } from 'node:test';
import { pairDesktopServer } from '#lib/api/desktopServers.js';
import { invalidateRemoteServers, qualifyRemotePath } from '#lib/api/remotePaths.js';
import type { ShareRecord } from '#lib/api/shares.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { shareStatusStore } from './shareStatus.svelte';

const realFetch = globalThis.fetch;
const realWindow = globalThis.window;
const SERVER_ID = '11111111-1111-4111-8111-111111111111';
const REMOTE_SERVER = {
	id: SERVER_ID,
	name: 'NAS',
	url: 'https://nas.example.com/',
	expiresAt: '2027-01-01T00:00:00Z'
};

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
	invalidateRemoteServers();
	Object.assign(globalThis, { fetch: realFetch, window: realWindow });
});

function deferred<T>() {
	let resolve!: (value: T) => void;
	let reject!: (reason?: unknown) => void;
	const promise = new Promise<T>((res, rej) => {
		resolve = res;
		reject = rej;
	});
	return { promise, resolve, reject };
}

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

	test('re-pairing a remote server clears cached remote values and expiry timers immediately without changing sessionSignal', async () => {
		const soon = new Date(Date.now() + 35).toISOString();
		const later = new Date(Date.now() + 250).toISOString();
		let remoteShares: ShareRecord[] = [
			shareRecord('media/old.mp4', soon),
			shareRecord('media/old.mp4', later)
		];
		const localShares = [shareRecord('media/local.mp4', '0001-01-01T00:00:00Z')];

		Object.assign(globalThis, {
			window: { location: { origin: 'http://localhost' } },
			fetch: async (input: string | URL | Request) => {
				const url =
					typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
				if (url.endsWith('/api/v1/desktop/servers')) {
					return Response.json({ servers: [REMOTE_SERVER] });
				}
				if (url.endsWith(`/api/v1/desktop/servers/${SERVER_ID}/pair`)) {
					return Response.json(REMOTE_SERVER);
				}
				if (url.endsWith(`/api/v1/desktop/servers/${SERVER_ID}/api/v1/shares`)) {
					return Response.json({ shares: remoteShares });
				}
				if (url.endsWith('/api/v1/shares')) {
					return Response.json({ shares: localShares });
				}
				throw new Error(`Unexpected fetch: ${url}`);
			}
		});

		const remoteFolder = qualifyRemotePath(SERVER_ID, 'media');
		const oldRemoteFile = qualifyRemotePath(SERVER_ID, 'media/old.mp4');
		const newRemoteFile = qualifyRemotePath(SERVER_ID, 'media/new.mp4');

		shareStatusStore.refresh('media');
		shareStatusStore.refresh(remoteFolder);
		await sleep(15);
		assert.deepEqual(shareStatusStore.get('media/local.mp4'), { links: 1, expiresAt: null });
		assert.deepEqual(shareStatusStore.get(oldRemoteFile), { links: 2, expiresAt: later });

		const signalBefore = settingsStore.sessionSignal;
		await pairDesktopServer(SERVER_ID, 'pair-code');

		// Re-pairing keeps the same sessionSignal, clears remote values immediately, and keeps local.
		assert.equal(settingsStore.sessionSignal, signalBefore);
		assert.equal(shareStatusStore.get(oldRemoteFile), undefined);
		assert.deepEqual(shareStatusStore.get('media/local.mp4'), { links: 1, expiresAt: null });

		// The prior remote expiry timer must not fire and restore the old account's remaining link.
		await sleep(55);
		assert.equal(shareStatusStore.get(oldRemoteFile), undefined);

		// Subsequent reads load the newly paired account's shares normally.
		remoteShares = [shareRecord('media/new.mp4', '0001-01-01T00:00:00Z')];
		shareStatusStore.refresh(remoteFolder);
		await sleep(15);
		assert.equal(shareStatusStore.get(oldRemoteFile), undefined);
		assert.deepEqual(shareStatusStore.get(newRemoteFile), { links: 1, expiresAt: null });
	});

	test('ignores in-flight remote reads started before re-pairing and starts fresh reads cleanly', async () => {
		const firstRead = deferred<Response>();
		const secondRead = deferred<Response>();
		let shareReadCount = 0;

		Object.assign(globalThis, {
			window: { location: { origin: 'http://localhost' } },
			fetch: async (input: string | URL | Request) => {
				const url =
					typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
				if (url.endsWith('/api/v1/desktop/servers')) {
					return Response.json({ servers: [REMOTE_SERVER] });
				}
				if (url.endsWith(`/api/v1/desktop/servers/${SERVER_ID}/pair`)) {
					return Response.json(REMOTE_SERVER);
				}
				if (url.endsWith(`/api/v1/desktop/servers/${SERVER_ID}/api/v1/shares`)) {
					shareReadCount++;
					if (shareReadCount === 1) return firstRead.promise;
					if (shareReadCount === 2) return secondRead.promise;
					throw new Error(`Unexpected extra remote share read #${shareReadCount}`);
				}
				throw new Error(`Unexpected fetch: ${url}`);
			}
		});

		const remoteFolder = qualifyRemotePath(SERVER_ID, 'media');
		const oldRemoteFile = qualifyRemotePath(SERVER_ID, 'media/old.mp4');
		const newRemoteFile = qualifyRemotePath(SERVER_ID, 'media/new.mp4');

		shareStatusStore.refresh(remoteFolder);
		// Queue a follow-up on the pre-pairing read to ensure invalidation drops it too.
		shareStatusStore.refresh(remoteFolder);
		await sleep(10);
		assert.equal(shareReadCount, 1);

		await pairDesktopServer(SERVER_ID, 'pair-code');

		// A fresh read starts immediately without waiting for the stale pre-pairing read.
		shareStatusStore.refresh(remoteFolder);
		await sleep(10);
		assert.equal(shareReadCount, 2);

		// Even if the stale pre-pairing read settles after re-pairing, it cannot restore old values.
		firstRead.resolve(Response.json({ shares: [shareRecord('media/old.mp4')] }));
		await sleep(15);
		assert.equal(shareStatusStore.get(oldRemoteFile), undefined);
		assert.equal(shareReadCount, 2);

		// The post-pairing read populates the new account's share status normally.
		secondRead.resolve(Response.json({ shares: [shareRecord('media/new.mp4')] }));
		await sleep(15);
		assert.equal(shareStatusStore.get(oldRemoteFile), undefined);
		assert.deepEqual(shareStatusStore.get(newRemoteFile), { links: 1, expiresAt: null });
	});
});
