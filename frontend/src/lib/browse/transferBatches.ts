import type { EntrySide, JobAnswer, JobQuestion } from '#lib/api/jobQuestions.js';

/** The answers the server accepts for a question, in button order. */
export function answersFor(question: JobQuestion): JobAnswer[] {
	switch (question.kind) {
		case 'conflict': {
			const answers: JobAnswer[] = ['skip', 'rename'];
			if (question.canReplace) answers.push('replace');
			if (question.canMerge) answers.push('merge');
			return answers;
		}
		case 'failed':
			return ['skip', 'retry'];
		case 'noSpace':
			return ['continue'];
	}
}

type EntryKind = 'file' | 'folder';

/**
 * Questions one answer can cover for the rest of a batch. A conflict is
 * remembered by its existing and incoming kinds, as the server does, so a
 * Replace given for two files never removes a folder.
 */
type RememberedKind = `conflict:${EntryKind}:${EntryKind}` | 'failed' | 'noSpace';

function entryKind(side: EntrySide): EntryKind {
	return side.isDir ? 'folder' : 'file';
}

function rememberedKind(question: JobQuestion): RememberedKind {
	switch (question.kind) {
		case 'conflict':
			return `conflict:${entryKind(question.existing)}:${entryKind(question.incoming)}`;
		case 'failed':
		case 'noSpace':
			return question.kind;
	}
}

export interface Reply {
	answer: JobAnswer;
	applyToRest: boolean;
}

/** The jobs one paste or drop starts, one per item. */
export interface TransferBatch {
	readonly jobs: ReadonlySet<string>;
	readonly cancelled: boolean;
	add(jobId: string): void;
	/** Submission ended; a batch with no active job left can be forgotten. */
	finish(): void;
}

class Batch implements TransferBatch {
	readonly jobs = new Set<string>();
	readonly answers = new Map<RememberedKind, JobAnswer>();
	cancelled = false;
	submitting = true;

	add(jobId: string) {
		this.jobs.add(jobId);
	}

	finish() {
		this.submitting = false;
	}
}

/**
 * Remembers the answers a user gives "for the rest" across the jobs of one
 * batch. The server remembers them inside each job; this covers the other jobs.
 */
export class TransferBatches {
	private batches: Batch[] = [];

	/** Starts a batch, forgetting finished batches whose jobs are all done. */
	start(isActive: (jobId: string) => boolean): TransferBatch {
		this.batches = this.batches.filter(
			(batch) => batch.submitting || Array.from(batch.jobs).some(isActive)
		);
		const batch = new Batch();
		this.batches.push(batch);
		return batch;
	}

	private batchOf(jobId: string): Batch | undefined {
		return this.batches.find((batch) => batch.jobs.has(jobId));
	}

	/**
	 * Keeps a reply the user gave for the rest. A failure remembers only Skip, as the
	 * server does. Each job checks free space for its own item, so one Continue covers
	 * the whole batch and a paste asks about space at most once.
	 */
	remember(jobId: string, question: JobQuestion, reply: Reply): void {
		const kind = rememberedKind(question);
		const batch = this.batchOf(jobId);
		if (!batch || (!reply.applyToRest && kind !== 'noSpace')) return;
		if (kind === 'failed' && reply.answer !== 'skip') return;
		batch.answers.set(kind, reply.answer);
	}

	/** The batch's remembered reply to this question, if one fits it. */
	replyFor(jobId: string, question: JobQuestion): Reply | null {
		const answer = this.batchOf(jobId)?.answers.get(rememberedKind(question));
		if (!answer || !answersFor(question).includes(answer)) return null;
		return { answer, applyToRest: true };
	}

	/** Cancels jobId's batch and returns its jobs, or jobId alone outside a batch. */
	cancel(jobId: string): string[] {
		const batch = this.batchOf(jobId);
		if (!batch) return [jobId];
		batch.cancelled = true;
		return Array.from(batch.jobs);
	}
}
