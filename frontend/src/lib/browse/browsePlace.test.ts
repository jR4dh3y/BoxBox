import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseBrowsePlace } from './browsePlace';

test('Recent is a page, so a mount called "recent" stays a folder', () => {
	const params = (query: string) => new URLSearchParams(query);
	assert.deepEqual(parseBrowsePlace(params('page=recent')), { kind: 'recent' });
	assert.deepEqual(parseBrowsePlace(params('page=recent&path=media')), { kind: 'recent' });
	assert.deepEqual(parseBrowsePlace(params('path=recent')), { kind: 'folder', path: 'recent' });
	assert.deepEqual(parseBrowsePlace(params('path=/media/a/')), { kind: 'folder', path: 'media/a' });
	assert.deepEqual(parseBrowsePlace(params('page=trash')), { kind: 'folder', path: '' });
});
