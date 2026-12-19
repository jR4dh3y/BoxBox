import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { recentBatch, rememberUse } from './recentUse';

const realFetch = globalThis.fetch;
const realWindow = globalThis.window;
afterEach(() => {
	Object.assign(globalThis, { fetch: realFetch, window: realWindow });
});

/** Collects the bodies sent to POST /recent. */
function captureRecords() {
	const bodies: { paths: string[] }[] = [];
	Object.assign(globalThis, {
		window: { location: { origin: 'http://localhost' } },
		fetch: async (input: string, init: RequestInit) => {
			if (new URL(input).pathname.endsWith('/recent') && typeof init.body === 'string')
				bodies.push(JSON.parse(init.body));
			return new Response(null, { status: 204 });
		}
	});
	return bodies;
}
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

test('a batch longer than Recent keeps its newest 200 of this server', () => {
	const paths = Array.from({ length: 250 }, (_, index) => `media/f${index}.txt`);
	const batch = recentBatch([...paths, '@remote/0b6f3a5e-6d1c-4b8e-9b44-2f1c7c9d4a10/media/a.txt']);
	assert.equal(batch.length, 200);
	assert.equal(batch[0], 'media/f50.txt');
	assert.equal(batch.at(-1), 'media/f249.txt');
});

test('a use is sent with its sign-in and dropped once that sign-in ends', async () => {
	const bodies = captureRecords();
	const live = new AbortController();
	rememberUse(['media/a.txt'], live.signal);
	await settle();
	assert.deepEqual(bodies, [{ paths: ['media/a.txt'] }]);

	const ended = new AbortController();
	rememberUse(['media/b.txt'], ended.signal);
	// Signed out while the recording code loads: nothing reaches the next account.
	ended.abort();
	rememberUse(['media/c.txt'], ended.signal);
	await settle();
	assert.equal(bodies.length, 1);
});
