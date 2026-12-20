import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { ShareRecord } from '#lib/api/shares.js';
import { expiryLabel, nextShareExpiry, sharedLabel, shareStatuses } from './shareStatus';

const NOW = Date.parse('2026-12-03T12:00:00Z');
const NEVER = '0001-01-01T00:00:00Z';

function share(path: string, expiresAt?: string): ShareRecord {
	const permissions = {
		view: true,
		download: true,
		upload: false,
		delete: false,
		manage: false,
		canReplace: false
	};
	return {
		id: `${path}:${expiresAt ?? 'never'}`,
		token: 't',
		url: '/s/t',
		fileName: path.split('/').at(-1) ?? path,
		path,
		isFolder: false,
		permissions,
		maxUploadBytes: 0,
		createdAt: '2026-12-01T00:00:00Z',
		expiresAt,
		deleteOnExpiry: false
	};
}

test('an item with one link reports its deadline', () => {
	const statuses = shareStatuses([share('media/a.mp4', '2026-12-10T00:00:00Z')], NOW);
	assert.deepEqual(statuses.get('media/a.mp4'), { links: 1, expiresAt: '2026-12-10T00:00:00Z' });
	assert.equal(statuses.get('media/b.mp4'), undefined);
});

test('the zero time the server sends for a link without expiry means never', () => {
	const status = shareStatuses([share('media/a.mp4', NEVER)], NOW).get('media/a.mp4');
	assert.deepEqual(status, { links: 1, expiresAt: null });
	assert.equal(expiryLabel(status, 'default', false), 'Never');
	assert.equal(sharedLabel(status), 'Yes');
});

test('several links report the last deadline, and never wins', () => {
	const later = shareStatuses(
		[share('a', '2026-12-10T00:00:00Z'), share('a', '2026-12-20T00:00:00Z')],
		NOW
	).get('a');
	assert.deepEqual(later, { links: 2, expiresAt: '2026-12-20T00:00:00Z' });
	assert.equal(sharedLabel(later), '2 links');
	const never = shareStatuses([share('a', '2026-12-10T00:00:00Z'), share('a')], NOW).get('a');
	assert.deepEqual(never, { links: 2, expiresAt: null });
});

test('a link that already ended does not count', () => {
	const statuses = shareStatuses(
		[share('a', '2026-12-01T00:00:00Z'), share('b', '2026-12-01T00:00:00Z'), share('b')],
		NOW
	);
	assert.equal(statuses.get('a'), undefined);
	assert.deepEqual(statuses.get('b'), { links: 1, expiresAt: null });
	assert.equal(sharedLabel(undefined), '');
	assert.equal(expiryLabel(undefined, 'default', false), '');
});

test('nextShareExpiry returns the earliest active finite deadline', () => {
	const earliest = '2026-12-05T00:00:00Z';
	const later = '2026-12-20T00:00:00Z';
	assert.equal(
		nextShareExpiry(
			[
				share('expired', '2026-12-01T00:00:00Z'),
				share('never', NEVER),
				share('a', later),
				share('a', earliest)
			],
			NOW
		),
		Date.parse(earliest)
	);
	assert.equal(
		nextShareExpiry([share('expired', '2026-12-01T00:00:00Z'), share('never', NEVER)], NOW),
		null
	);
});
