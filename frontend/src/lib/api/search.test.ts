import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { parseSearchCatalogItem } from './catalogItem';
import { search } from './search';

describe('older server search compatibility', () => {
	test('fills in kind and date defaults when catalog fields are absent', () => {
		const item = parseSearchCatalogItem({
			name: 'holiday.jpg',
			path: 'media/holiday.jpg',
			size: 1024,
			isDir: false,
			modTime: '2026-11-02T10:20:30Z',
			permissions: '-rw-r--r--'
		});
		assert.equal(item.kind, 'image');
		assert.equal(item.date, '2026-11-02T10:20:30Z');

		const folder = parseSearchCatalogItem({
			name: 'Trips',
			path: 'media/Trips',
			size: 0,
			isDir: true,
			modTime: '2026-11-02T10:20:30Z',
			permissions: 'drwxr-xr-x'
		});
		assert.equal(folder.kind, 'folder');
	});

	test('accepts a pre-0.8 search response without coverage, indexing or meaning', async () => {
		const originalFetch = globalThis.fetch;
		const previousWindow = globalThis.window;
		const stubFetch: typeof fetch = Object.assign(
			async () =>
				new Response(
					JSON.stringify({
						path: 'media',
						query: 'notes',
						count: 1,
						results: [
							{
								name: 'notes.pdf',
								path: 'media/notes.pdf',
								size: 512,
								isDir: false,
								modTime: '2026-10-01T12:00:00Z',
								permissions: '-rw-r--r--'
							}
						]
					}),
					{ status: 200, headers: { 'Content-Type': 'application/json' } }
				),
			{ preconnect: originalFetch.preconnect }
		);
		Object.assign(globalThis, {
			fetch: stubFetch,
			window: Object.assign(new EventTarget(), { location: { origin: 'http://localhost' } })
		});
		try {
			const response = await search('media', 'notes');
			assert.equal(response.coverage, 'names');
			assert.deepEqual(response.indexing, []);
			assert.equal(response.meaning, 'off');
			assert.equal(response.results.length, 1);
			assert.equal(response.results[0].kind, 'pdf');
			assert.equal(response.results[0].date, '2026-10-01T12:00:00Z');
		} finally {
			Object.assign(globalThis, { fetch: originalFetch, window: previousWindow });
		}
	});
});
