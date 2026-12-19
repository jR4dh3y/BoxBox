import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { createJob } from './jobs';

const realFetch = globalThis.fetch;
const realWindow = globalThis.window;

afterEach(() => {
	Object.assign(globalThis, { fetch: realFetch, window: realWindow });
});

test('only the server that served the app is asked to ask', async () => {
	const server = '6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b';
	const bodies = new Map<string, unknown>();
	Object.assign(globalThis, {
		window: { location: { origin: 'http://localhost' } },
		fetch: async (input: string | URL | Request, init?: RequestInit) => {
			const url = new URL(String(input));
			bodies.set(url.pathname, JSON.parse(String(init?.body)));
			return Response.json(
				{
					id: 'job-1',
					type: 'copy',
					state: 'pending',
					progress: 0,
					sourcePath: 'media/a',
					createdAt: '2026-01-01T00:00:00Z'
				},
				{ status: 202 }
			);
		}
	});
	await createJob({ type: 'copy', sourcePath: 'media/a', destPath: 'media/b', ask: true });
	// A paired server may predate `ask`, and its strict decoder would reject the job.
	await createJob({
		type: 'copy',
		sourcePath: `@remote/${server}/media/a`,
		destPath: `@remote/${server}/media/b`,
		ask: true
	});
	assert.deepEqual(bodies.get('/api/v1/jobs'), {
		type: 'copy',
		sourcePath: 'media/a',
		destPath: 'media/b',
		ask: true
	});
	assert.deepEqual(bodies.get(`/api/v1/desktop/servers/${server}/api/v1/jobs`), {
		type: 'copy',
		sourcePath: 'media/a',
		destPath: 'media/b'
	});
});
