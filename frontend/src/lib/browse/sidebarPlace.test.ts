import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { MountPoint } from '#lib/api/files.js';
import { placeCard } from './sidebarPlace';

const roots: MountPoint[] = [
	{ name: 'media', path: '/data/media', readOnly: false },
	{ name: 'media/movies', path: '/mnt/movies/', readOnly: false },
	{ name: 'system', path: '/', readOnly: true },
	{ name: 'c', path: 'C:\\', readOnly: false },
	{
		name: '@remote/0b5a0c4e-5c2d-4d4b-9d6c-1f1e2d3c4b5a/music',
		path: '@remote/0b5a0c4e-5c2d-4d4b-9d6c-1f1e2d3c4b5a/music',
		readOnly: false,
		label: 'music',
		serverName: 'Living room NAS'
	}
];

const favorite = (path: string) => {
	const { origin, location } = placeCard(roots, { kind: 'favorite', path, name: 'x' });
	return [origin, location];
};

test("a folder's card names it by its real path, under the mount that holds it most closely", () => {
	assert.deepEqual(favorite('media/photos/2026'), ['This server', '/data/media/photos/2026']);
	assert.deepEqual(favorite('media/movies/new'), ['This server', '/mnt/movies/new']);
	assert.deepEqual(favorite('system'), ['This server', '/']);
	assert.deepEqual(favorite('c/Users/me'), ['This server', 'C:\\Users\\me']);
});

test("a paired server's folder is named by its server and its path there", () => {
	assert.deepEqual(favorite('@remote/0b5a0c4e-5c2d-4d4b-9d6c-1f1e2d3c4b5a/music/jazz'), [
		'Living room NAS',
		'music/jazz'
	]);
});

test('a place is named as its row shows it, a favorite as it was pinned, and Recent has no path', () => {
	assert.equal(
		placeCard(roots, { kind: 'place', path: 'media', name: 'my music' }).name,
		'My Music'
	);
	assert.equal(
		placeCard(roots, { kind: 'favorite', path: 'media', name: 'my music' }).name,
		'my music'
	);
	assert.deepEqual(placeCard(roots, { kind: 'recent' }), {
		name: 'Recent',
		origin: 'This server',
		location: null
	});
});
