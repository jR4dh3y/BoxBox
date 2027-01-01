import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseBrowsePlace, samePlace } from './browsePlace';

test('Special pages use page=, so mounts named "recent" or "trash" stay folders', () => {
	const params = (query: string) => new URLSearchParams(query);
	assert.deepEqual(parseBrowsePlace(params('page=recent')), { kind: 'recent' });
	assert.deepEqual(parseBrowsePlace(params('page=recent&path=media')), { kind: 'recent' });
	assert.deepEqual(parseBrowsePlace(params('page=shared-with-me')), { kind: 'shared-with-me' });
	assert.deepEqual(parseBrowsePlace(params('page=trash')), { kind: 'trash' });
	assert.deepEqual(parseBrowsePlace(params('path=recent')), { kind: 'folder', path: 'recent' });
	assert.deepEqual(parseBrowsePlace(params('path=trash')), { kind: 'folder', path: 'trash' });
	assert.deepEqual(parseBrowsePlace(params('path=/media/a/')), { kind: 'folder', path: 'media/a' });
	assert.deepEqual(parseBrowsePlace(params('page=unknown')), { kind: 'folder', path: '' });
	assert.equal(samePlace({ kind: 'trash' }, { kind: 'trash' }), true);
	assert.equal(samePlace({ kind: 'trash' }, { kind: 'shared-with-me' }), false);
});
