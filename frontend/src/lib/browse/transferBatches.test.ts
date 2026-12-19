import assert from 'node:assert/strict';
import test from 'node:test';
import type { JobQuestion } from '#lib/api/jobQuestions.js';
import { TransferBatches } from './transferBatches.js';

const side = { isDir: false, size: 1, modified: '2026-01-01T00:00:00Z' };

function conflict(
	id: string,
	folders = false,
	canReplace = true,
	existingIsDir = folders
): JobQuestion {
	return {
		kind: 'conflict',
		id,
		name: 'a',
		parent: 'b',
		existing: { ...side, isDir: existingIsDir },
		incoming: { ...side, isDir: folders },
		renameTo: 'a (copy 1)',
		canMerge: folders,
		canReplace
	};
}

const failure = (id: string): JobQuestion => ({ kind: 'failed', id, path: 'a', error: 'denied' });

test('an answer for the rest answers the batch’s other jobs of the same kind', () => {
	const batches = new TransferBatches();
	const batch = batches.start(() => true);
	for (const id of ['one', 'two']) batch.add(id);
	const other = batches.start(() => true);
	other.add('elsewhere');

	assert.equal(batches.replyFor('two', conflict('q2')), null);
	batches.remember('one', conflict('q1'), { answer: 'replace', applyToRest: true });
	batches.remember('one', conflict('q1f', true), { answer: 'merge', applyToRest: true });

	assert.deepEqual(batches.replyFor('two', conflict('q2')), {
		answer: 'replace',
		applyToRest: true
	});
	assert.deepEqual(batches.replyFor('two', conflict('q3', true)), {
		answer: 'merge',
		applyToRest: true
	});
	// Another paste's jobs, and a question the answer does not fit, still ask.
	assert.equal(batches.replyFor('elsewhere', conflict('q4')), null);
	assert.equal(batches.replyFor('two', conflict('q5', false, false)), null);
	assert.equal(batches.replyFor('two', { kind: 'noSpace', id: 'q6', needed: 2, free: 1 }), null);
});

test('only Skip is remembered for failures, and only when asked to', () => {
	const batches = new TransferBatches();
	const batch = batches.start(() => true);
	batch.add('one');
	batch.add('two');
	batches.remember('one', failure('q1'), { answer: 'retry', applyToRest: true });
	batches.remember('one', conflict('q2'), { answer: 'rename', applyToRest: false });
	assert.equal(batches.replyFor('two', failure('q3')), null);
	assert.equal(batches.replyFor('two', conflict('q4')), null);
	batches.remember('one', failure('q5'), { answer: 'skip', applyToRest: true });
	assert.deepEqual(batches.replyFor('two', failure('q6')), { answer: 'skip', applyToRest: true });
});

test('cancel marks the batch and returns its jobs; finished batches are forgotten', () => {
	const batches = new TransferBatches();
	const batch = batches.start(() => true);
	batch.add('one');
	batch.add('two');
	assert.deepEqual(batches.cancel('two'), ['one', 'two']);
	assert.equal(batch.cancelled, true);
	assert.deepEqual(batches.cancel('loose'), ['loose']);

	batches.remember('one', failure('q1'), { answer: 'skip', applyToRest: true });
	batch.finish();
	batches.start(() => false);
	assert.equal(batches.replyFor('two', failure('q2')), null);
});

test('a Replace for two files does not answer a file arriving onto a folder', () => {
	const batches = new TransferBatches();
	const batch = batches.start(() => true);
	batch.add('one');
	batch.add('two');
	batches.remember('one', conflict('q1'), { answer: 'replace', applyToRest: true });
	assert.equal(batches.replyFor('two', conflict('q2', false, true, true)), null);
	assert.deepEqual(batches.replyFor('two', conflict('q3')), {
		answer: 'replace',
		applyToRest: true
	});
});

test('one Continue on too little space covers the rest of the batch', () => {
	const batches = new TransferBatches();
	const batch = batches.start(() => true);
	batch.add('one');
	batch.add('two');
	const noSpace = (id: string): JobQuestion => ({ kind: 'noSpace', id, needed: 2, free: 1 });
	batches.remember('one', noSpace('q1'), { answer: 'continue', applyToRest: false });
	assert.deepEqual(batches.replyFor('two', noSpace('q2')), {
		answer: 'continue',
		applyToRest: true
	});
});
