import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseDirectory } from './directory';

const entry = {
	name: 'été #1.txt',
	size: 12,
	isDir: false,
	modTime: '2026-10-23T00:00:00Z',
	permissions: '-rw-r--r--',
	mimeType: 'text/plain'
};
test('expands listing paths without losing metadata or encoding names', () => {
	assert.deepEqual(parseDirectory({ path: 'media/My Photos', items: [entry] }), {
		path: 'media/My Photos',
		items: [{ ...entry, path: 'media/My Photos/été #1.txt' }]
	});
	assert.deepEqual(parseDirectory({ path: 'media', items: [] }), { path: 'media', items: [] });
});
test('rejects malformed metadata and child names at the listing boundary', () => {
	for (const name of ['..', '.', 'nested/file', 'bad\0name']) {
		assert.throws(() => parseDirectory({ path: 'media', items: [{ ...entry, name }] }));
	}
	for (const change of [{ size: '12' }, { isDir: 1 }, { permissions: null }, { name: '' }]) {
		assert.throws(() => parseDirectory({ path: 'media', items: [{ ...entry, ...change }] }));
	}
});
test('a symlink stays itself and carries what it points to', () => {
	const link = { ...entry, name: 'Link to photos', permissions: 'Lrwxrwxrwx', isDir: false };
	const [parsed] = parseDirectory({
		path: 'media',
		items: [{ ...link, link: { isDir: true, extra: 1 } }]
	}).items;
	assert.deepEqual(parsed, { ...link, path: 'media/Link to photos', link: { isDir: true } });
	assert.throws(() =>
		parseDirectory({ path: 'media', items: [{ ...link, link: { isDir: 'yes' } }] })
	);
});
test('an entry its folder lists in .hidden is marked, and others carry no flag', () => {
	const { items } = parseDirectory({
		path: 'media',
		items: [
			{ ...entry, name: 'listed', hidden: true },
			{ ...entry, name: 'shown', hidden: false },
			{ ...entry, name: 'plain' }
		]
	});
	assert.deepEqual(
		items.map((item) => [item.name, 'hidden' in item ? item.hidden : 'none']),
		[
			['listed', true],
			['shown', 'none'],
			['plain', 'none']
		]
	);
	assert.throws(() => parseDirectory({ path: 'media', items: [{ ...entry, hidden: 'yes' }] }));
});
