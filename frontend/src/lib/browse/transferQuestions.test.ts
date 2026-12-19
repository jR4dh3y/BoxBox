import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import type { JobQuestion } from '#lib/api/jobQuestions.js';
import type { WaitingJob } from '#lib/api/jobs.js';
import { jobsStore } from '#lib/stores/jobs.svelte.js';
import { transferQuestions } from './transferQuestions.svelte.js';

const realFetch = globalThis.fetch;
const realWindow = globalThis.window;

afterEach(() => {
	Object.assign(globalThis, { fetch: realFetch, window: realWindow });
	jobsStore.reset();
});

function waiting(id: string, createdAt: string): WaitingJob {
	const side = { isDir: false, size: 1, modified: '2026-01-01T00:00:00Z' };
	const question: JobQuestion = {
		kind: 'conflict',
		id: `${id}-question`,
		name: 'a',
		parent: 'b',
		existing: side,
		incoming: side,
		renameTo: 'a (copy 1)',
		canMerge: false,
		canReplace: true
	};
	return {
		id,
		type: 'copy',
		state: 'waiting',
		question,
		progress: 0,
		sourcePath: `a/${id}`,
		createdAt
	};
}

test('a remembered answer that fails to send shows its question', async () => {
	const answered: string[] = [];
	Object.assign(globalThis, {
		window: { location: { origin: 'http://localhost' } },
		fetch: async (input: string | URL | Request) => {
			const url = String(input);
			answered.push(url);
			if (url.includes('/jobs/two/answer'))
				return Response.json({ error: 'Server unavailable' }, { status: 503 });
			return Response.json({ ...waiting('one', '2026-01-01T00:00:00Z'), state: 'running' });
		}
	});
	const one = waiting('one', '2026-01-01T00:00:00Z');
	const two = waiting('two', '2026-01-01T00:00:01Z');
	const batch = transferQuestions.startBatch();
	for (const job of [one, two]) {
		jobsStore.upsertJob(job);
		transferQuestions.track(batch, job);
	}
	batch.finish();
	assert.equal(transferQuestions.current?.id, 'one');

	await transferQuestions.answer(one, 'skip', true);
	await new Promise((resolve) => setTimeout(resolve, 0));

	assert.equal(answered.filter((url) => url.endsWith('/answer')).length, 2);
	assert.equal(transferQuestions.current?.id, 'two', 'the user answers it instead');
});

test('an answer for the rest that fails to send keeps its question and is not remembered', async () => {
	const answered: string[] = [];
	Object.assign(globalThis, {
		window: { location: { origin: 'http://localhost' } },
		fetch: async (input: string | URL | Request) => {
			answered.push(String(input));
			return Response.json({ error: 'Server unavailable' }, { status: 503 });
		}
	});
	// Question ids differ from the other test's; the module keeps what it sent.
	const one = waiting('three', '2026-01-01T00:00:00Z');
	const two = waiting('four', '2026-01-01T00:00:01Z');
	const batch = transferQuestions.startBatch();
	for (const job of [one, two]) {
		jobsStore.upsertJob(job);
		transferQuestions.track(batch, job);
	}
	batch.finish();

	await transferQuestions.answer(one, 'replace', true);
	await new Promise((resolve) => setTimeout(resolve, 0));

	assert.deepEqual(
		answered.filter((url) => url.endsWith('/answer')).map((url) => url.split('/jobs/')[1]),
		['three/answer'],
		'the other job is not answered with a reply the server did not take'
	);
	assert.equal(transferQuestions.current?.id, 'three', 'the user answers it again');
});
