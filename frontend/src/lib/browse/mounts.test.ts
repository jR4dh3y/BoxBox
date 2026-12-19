import assert from 'node:assert/strict';
import { test } from 'node:test';
import { canLinkInto } from './linkDrop';
import { mountOf } from './mounts';

const roots = [
	{ name: 'media', readOnly: false },
	{ name: 'media/archive', readOnly: false },
	{ name: 'mediathek', readOnly: false },
	{ name: 'shelf', readOnly: true }
];

test('a path is on the deepest mount whose name it starts with', () => {
	assert.equal(mountOf(roots, 'media/archive/2024')?.name, 'media/archive');
	assert.equal(mountOf(roots, 'media/films')?.name, 'media');
	assert.equal(mountOf(roots, 'mediathek/a')?.name, 'mediathek');
	assert.equal(mountOf(roots, 'elsewhere/a'), undefined);
});

test('links are offered only to items on the folder’s own writable mount', () => {
	const film = { path: 'media/films/a.mkv' };
	assert.equal(canLinkInto(roots, [film], 'media'), true);
	assert.equal(canLinkInto(roots, [film], 'media/archive'), false);
	assert.equal(canLinkInto(roots, [film, { path: 'mediathek/b' }], 'media'), false);
	assert.equal(canLinkInto(roots, [{ path: 'shelf/a' }], 'shelf'), false);
	assert.equal(canLinkInto(roots, [], 'media'), false);
});

test('no link is offered to the folder it would go in, or a folder above it', () => {
	const films = { path: 'media/films' };
	assert.equal(canLinkInto(roots, [films], 'media/films'), false);
	assert.equal(canLinkInto(roots, [films], 'media/films/2024'), false);
	assert.equal(canLinkInto(roots, [films], 'media/films 2'), true);
});
