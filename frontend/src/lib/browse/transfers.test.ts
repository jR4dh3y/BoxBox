import assert from 'node:assert/strict';
import test from 'node:test';
import type { CreateJobRequest, Job, WaitingJob } from '#lib/api/jobs.js';
import { submitTransfers, type TransferSource } from './transfers.js';

function source(name: string, path = `source/${name}`): TransferSource {
	return { name, path, isDir: false };
}

function job(id: string, request: CreateJobRequest): Exclude<Job, WaitingJob> {
	return {
		id,
		type: request.type,
		state: 'pending',
		progress: 0,
		sourcePath: request.sourcePath,
		...('destPath' in request ? { destPath: request.destPath } : {}),
		createdAt: '2026-10-21T00:00:00.000Z'
	};
}

test('submits one asking job per item, waiting for each request before the next', async () => {
	const requests: CreateJobRequest[] = [];
	let releaseFirst: (() => void) | undefined;
	let startedFirst: (() => void) | undefined;
	const firstStarted = new Promise<void>((resolve) => (startedFirst = resolve));
	const firstRequest = new Promise<void>((resolve) => (releaseFirst = resolve));
	const created: string[] = [];

	const submission = submitTransfers('move', [source('one'), source('two')], 'destination', {
		onJobCreated: (job) => created.push(job.id),
		createJob: async (request) => {
			requests.push(request);
			if (requests.length === 1) {
				startedFirst?.();
				await firstRequest;
			}
			return job(`job-${requests.length}`, request);
		}
	});
	await firstStarted;
	assert.equal(requests.length, 1);
	releaseFirst?.();
	const result = await submission;

	assert.equal(result.state, 'submitted');
	assert.deepEqual(created, ['job-1', 'job-2']);
	// The destination keeps the item's own name; the server asks when it is taken.
	assert.deepEqual(requests, [
		{ type: 'move', sourcePath: 'source/one', destPath: 'destination/one', ask: true },
		{ type: 'move', sourcePath: 'source/two', destPath: 'destination/two', ask: true }
	]);
});

test('a request error or a failed job stops the rest of the batch', async () => {
	const requestError = new Error('server unavailable');
	let calls = 0;
	const failedRequest = await submitTransfers('copy', [source('one'), source('two')], 'd', {
		createJob: async () => {
			calls++;
			throw requestError;
		}
	});
	assert.deepEqual(failedRequest, { state: 'failed', jobs: [], error: requestError });
	assert.equal(calls, 1);

	const failedJob = await submitTransfers('copy', [source('one'), source('two')], 'd', {
		createJob: async (request) => ({
			...job('job-failed', request),
			state: 'failed',
			error: 'job queue is full'
		})
	});
	assert.equal(failedJob.state, 'failed');
	if (failedJob.state !== 'failed') throw new Error('expected a failed batch');
	assert.equal(failedJob.jobs.length, 1);
	assert.equal(failedJob.error instanceof Error && failedJob.error.message, 'job queue is full');
});

test('a cancelled batch sends no more requests', async () => {
	let stopped = false;
	const result = await submitTransfers('copy', [source('one'), source('two')], 'd', {
		stopped: () => stopped,
		onJobCreated: () => (stopped = true),
		createJob: async (request) => job('job-1', request)
	});
	assert.equal(result.state, 'stopped');
	assert.equal(result.jobs.length, 1);
});

test('rejects invalid names and moves between servers before sending anything', async () => {
	const createJob = async (): Promise<Job> => {
		throw new Error('must not be called');
	};
	await assert.rejects(
		submitTransfers('copy', [source('')], 'd', { createJob }),
		/A transfer item has an invalid name or path/
	);
	await assert.rejects(
		submitTransfers(
			'move',
			[source('one', '@remote/2f1d7a4e-8f6b-4e0c-9a51-3c2d1e0f9b8a/media/one')],
			'media',
			{ createJob }
		),
		/Moving between servers is unavailable/
	);
});

test('paired copies reserve sibling names, keep both or skip without asking the server', async () => {
	const dir = '@remote/2f1d7a4e-8f6b-4e0c-9a51-3c2d1e0f9b8a/media';
	const requests: CreateJobRequest[] = [];
	const result = await submitTransfers(
		'copy',
		[source('a.txt', dir + '/a.txt'), source('a.txt'), source('skip')],
		dir,
		{
			destinationNames: async () => ['a.txt', 'a (copy 1).txt', 'skip'],
			chooseConflict: async (name) => (name === 'skip' ? 'skip' : 'keep'),
			createJob: async (request) => {
				requests.push(request);
				return job(String(requests.length), request);
			}
		}
	);
	assert.equal(result.jobs.length, 2);
	// Paired copies are plain copy requests: a fresh name each, and never `ask`.
	const copies = requests.flatMap((r) => (r.type === 'copy' ? [r] : []));
	assert.equal(copies.length, requests.length);
	assert.deepEqual(
		copies.map((r) => r.destPath),
		[dir + '/a (copy 2).txt', dir + '/a (copy 3).txt']
	);
	assert.ok(copies.every((r) => !r.ask));
});
