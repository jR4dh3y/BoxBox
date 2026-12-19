import { untrack } from 'svelte';
import { SvelteSet } from 'svelte/reactivity';
import { ApiRequestError } from '#lib/api/client.js';
import type { JobAnswer } from '#lib/api/jobQuestions.js';
import { answerJob } from '#lib/api/jobAnswers.js';
import { cancelJob, isJobActive, type Job, type WaitingJob } from '#lib/api/jobs.js';
import { jobsStore } from '#lib/stores/jobs.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { TransferBatches, type Reply, type TransferBatch } from './transferBatches';

function message(error: unknown, fallback: string): string {
	return error instanceof Error ? error.message : fallback;
}

/** Shows asking jobs' questions one at a time and answers them, for this tab. */
class TransferQuestions {
	private batches = new TransferBatches();
	/** Questions answered from here; a job's snapshot shows one until the next event. */
	private sent = new SvelteSet<string>();
	/** Questions whose remembered answer failed to send; the user answers them. */
	private unsent = new SvelteSet<string>();

	/** The question to show: the oldest one that its batch does not answer itself. */
	current = $derived(
		jobsStore.waiting.find(
			(job) =>
				!this.sent.has(job.question.id) &&
				(this.unsent.has(job.question.id) || !this.batches.replyFor(job.id, job.question))
		) ?? null
	);

	/** Starts the batch for one paste or drop. */
	startBatch(): TransferBatch {
		return this.batches.start((id) => {
			const job = jobsStore.jobs.get(id);
			return job !== undefined && isJobActive(job);
		});
	}

	/** Adds a created job to its batch; a job that arrives after Cancel is cancelled too. */
	track(batch: TransferBatch, job: Job): void {
		batch.add(job.id);
		if (batch.cancelled && isJobActive(job))
			void cancelJob(job.id).catch((error: unknown) =>
				toastStore.error(message(error, 'Could not cancel transfer'))
			);
	}

	answer(job: WaitingJob, answer: JobAnswer, applyToRest: boolean): Promise<void> {
		const reply = { answer, applyToRest };
		this.batches.remember(job.id, job.question, reply);
		const sent = this.send(job, reply);
		// Jobs of the batch that already wait take a remembered answer now.
		this.answerRemembered(jobsStore.waiting);
		return sent;
	}

	/** Answers the waiting jobs their batch has an answer for. An effect calls this. */
	answerRemembered(waiting: readonly WaitingJob[]): void {
		for (const job of waiting) {
			const id = job.question.id;
			if (untrack(() => this.sent.has(id) || this.unsent.has(id))) continue;
			const reply = this.batches.replyFor(job.id, job.question);
			if (reply) void this.send(job, reply, true);
		}
	}

	/** Cancels the transfer the job belongs to: the job and the rest of its batch. */
	async cancel(job: Job): Promise<void> {
		const ids = this.batches.cancel(job.id).filter((id) => {
			const current = jobsStore.jobs.get(id);
			return current !== undefined && isJobActive(current);
		});
		const results = await Promise.allSettled(ids.map((id) => cancelJob(id)));
		const failure = results.find((result) => result.status === 'rejected');
		if (failure) toastStore.error(message(failure.reason, 'Could not cancel transfer'));
	}

	private async send(job: WaitingJob, reply: Reply, remembered = false): Promise<void> {
		const id = job.question.id;
		this.sent.add(id);
		this.unsent.delete(id);
		try {
			// Live updates report what the job does next; this reply may already be older.
			await answerJob(job.id, id, reply.answer, reply.applyToRest);
		} catch (error) {
			// A conflict means the question closed meanwhile: answered elsewhere, cancelled or timed out.
			if (error instanceof ApiRequestError && error.status === 409) return;
			this.sent.delete(id);
			if (remembered) this.unsent.add(id);
			toastStore.error(message(error, 'Could not answer'));
		}
	}
}

export const transferQuestions = new TransferQuestions();
