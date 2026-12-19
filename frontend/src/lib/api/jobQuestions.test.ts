import assert from 'node:assert/strict';
import test from 'node:test';
import type { PathReference } from './remotePaths.js';
import { parseJob } from './jobs.js';

const LOCAL: PathReference = { kind: 'local', path: '' };

function waiting(question: unknown) {
	return {
		id: 'job-1',
		type: 'copy',
		state: 'waiting',
		progress: 40,
		sourcePath: 'media/a.txt',
		destPath: 'backup/a.txt',
		createdAt: '2026-10-21T00:00:00Z',
		question
	};
}

test('a waiting job parses its question into the matching kind', () => {
	const side = { isDir: false, size: 3, modified: '2026-01-02T03:04:05Z' };
	const job = parseJob(
		waiting({
			id: 'q1',
			kind: 'conflict',
			name: 'a.txt',
			parent: 'backup',
			existing: side,
			incoming: { ...side, size: 5 },
			renameTo: 'a (copy 1).txt',
			canMerge: false,
			canReplace: true
		}),
		LOCAL
	);
	assert.equal(job.state, 'waiting');
	assert.deepEqual(job.question, {
		kind: 'conflict',
		id: 'q1',
		name: 'a.txt',
		parent: 'backup',
		existing: side,
		incoming: { ...side, size: 5 },
		renameTo: 'a (copy 1).txt',
		canMerge: false,
		canReplace: true
	});
	assert.deepEqual(
		parseJob(waiting({ id: 'q2', kind: 'noSpace', needed: 10, free: 4 }), LOCAL).question,
		{ kind: 'noSpace', id: 'q2', needed: 10, free: 4 }
	);
	assert.deepEqual(
		parseJob(waiting({ id: 'q3', kind: 'failed', path: 'media/a.txt', error: 'denied' }), LOCAL)
			.question,
		{ kind: 'failed', id: 'q3', path: 'media/a.txt', error: 'denied' }
	);
});

test('a waiting job without a well-formed question is rejected at the boundary', () => {
	assert.throws(() => parseJob(waiting(undefined), LOCAL), /Invalid job question/);
	assert.throws(() => parseJob(waiting({ id: 'q', kind: 'later' }), LOCAL), /Invalid job question/);
	assert.throws(
		() => parseJob(waiting({ id: 'q', kind: 'noSpace', needed: -1, free: 0 }), LOCAL),
		/Invalid job question/
	);
});
