/**
 * Background jobs the current user has started
 */

import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import {
	listJobs,
	isJobActive,
	isJobTerminal,
	type Job,
	type JobUpdate,
	type WaitingJob
} from '#lib/api/jobs.js';

function newestFirst(left: Job, right: Job): number {
	return new Date(right.createdAt).getTime() - new Date(left.createdAt).getTime();
}

/**
 * Delivery order is not state order. The server's revision orders two views of
 * a job; without one, jobs cannot restart or move backwards. A terminal job is
 * kept as it is, so it notifies once.
 */
export function mergeJob(current: Job | undefined, incoming: Job): Job {
	if (!current) return incoming;
	if (isJobTerminal(current)) return current;
	// Revisions start at 1.
	if (current.revision && incoming.revision && current.revision !== incoming.revision)
		return incoming.revision > current.revision ? incoming : current;
	if (isJobTerminal(incoming)) return incoming;
	if (current.state !== 'pending' && incoming.state === 'pending') return current;
	if (current.state === incoming.state && current.progress > incoming.progress) return current;
	return incoming;
}

class JobsStore {
	jobs = new SvelteMap<string, Job>();
	readonly recent = new SvelteSet<string>();
	/** Called when a pending or running job ends, however it ends: it may have changed files. */
	onFinished?: () => void;
	isLoading = $state(false);
	error = $state<string | null>(null);
	/** Invalidates overlapping loads and responses from a previous session. */
	private loadVersion = 0;
	/** Terminal objects are retained by mergeJob, so notifications stay once-only without retaining IDs. */
	private notifiedFinished = new WeakSet<Job>();
	/**
	 * The newest socket update per job we do not know yet. A fast job can finish, or
	 * ask, before its creation reply arrives, and the server sends nothing more after that.
	 */
	private earlyUpdates = new Map<string, JobUpdate>();
	/** Callers waiting for one job to end; nothing renders them. */
	readonly waiters = new Map<string, Set<(job?: Job) => void>>();

	/** Pending and running jobs, newest first */
	active = $derived(Array.from(this.jobs.values()).filter(isJobActive).sort(newestFirst));
	/** Jobs paused on a question, oldest first, so questions come in the order work started. */
	waiting = $derived(
		this.active.filter((job): job is WaitingJob => job.state === 'waiting').reverse()
	);

	async loadJobs(): Promise<void> {
		const version = ++this.loadVersion;
		const atRequest = new Map(this.jobs);
		this.isLoading = true;
		this.error = null;
		try {
			const response = await listJobs();
			if (version !== this.loadVersion) return;

			// Identity identifies writes during the request, not which server state is newer.
			// Merge by lifecycle too: a delayed creation reply must not undo server completion.
			const liveUpdates = Array.from(this.jobs).filter(([id, job]) => job !== atRequest.get(id));
			const wasActive = this.active;
			this.jobs.clear();
			for (const job of response.jobs) this.jobs.set(job.id, mergeJob(atRequest.get(job.id), job));
			for (const [id, job] of liveUpdates)
				this.jobs.set(id, mergeJob(job, this.jobs.get(id) ?? job));
			for (const id of this.recent) if (!this.jobs.has(id)) this.recent.delete(id);
			for (const id of this.waiters.keys()) if (!this.jobs.has(id)) this.settle(id);
			// Mark every completion, then invalidate once for the batch.
			if (wasActive.filter((job) => this.markFinished(this.jobs.get(job.id))).length)
				this.onFinished?.();
		} catch (err) {
			if (version === this.loadVersion) {
				this.error = err instanceof Error ? err.message : 'Failed to load jobs';
			}
		} finally {
			if (version === this.loadVersion) this.isLoading = false;
		}
	}

	/** A reconnect snapshot may contain historical completions; only known active jobs invalidate files. */
	reconcileJobs(jobs: Job[], owns?: (id: string) => boolean): void {
		let finished = false;
		const present = new Set(jobs.map((job) => job.id));
		for (const [id, job] of this.jobs)
			if (owns?.(id) && !present.has(id)) {
				this.jobs.delete(id);
				this.recent.delete(id);
				this.settle(id);
				if (isJobActive(job)) finished = true;
			}
		for (const job of jobs) {
			const existing = this.jobs.get(job.id);
			const merged = mergeJob(existing, job);
			this.jobs.set(job.id, merged);
			if (existing && isJobActive(existing) && this.markFinished(merged)) finished = true;
		}
		if (finished) this.onFinished?.();
	}

	/** Historical terminal jobs may be repeated after a reconnect, without a new filesystem change. */
	receiveJob(job: Job): void {
		const existing = this.jobs.get(job.id);
		if (existing && isJobTerminal(existing)) return;
		this.upsertJob(job);
	}

	upsertJob(job: Job): void {
		this.recent.add(job.id);
		const merged = mergeJob(this.jobs.get(job.id), job);
		this.jobs.set(job.id, merged);
		const early = this.earlyUpdates.get(job.id);
		this.earlyUpdates.delete(job.id);
		if (early && !isJobTerminal(merged)) {
			this.applyUpdate(merged, early);
			return;
		}
		// A newly created job may already be terminal in a reload received before its POST reply.
		if (this.markFinished(merged)) this.onFinished?.();
	}

	private markFinished(job: Job | undefined): boolean {
		if (!job || !isJobTerminal(job) || this.notifiedFinished.has(job)) return false;
		this.notifiedFinished.add(job);
		this.recent.add(job.id);
		this.settle(job.id, job);
		return true;
	}

	private settle(id: string, job?: Job): void {
		const waiters = this.waiters.get(id);
		this.waiters.delete(id);
		for (const notify of waiters ?? []) notify(job);
	}

	updateFromWebSocket(update: JobUpdate): void {
		const existing = this.jobs.get(update.jobId);
		if (!existing) {
			this.earlyUpdates.delete(update.jobId);
			this.earlyUpdates.set(update.jobId, update);
			// Updates for jobs another tab started are never claimed; keep only a few.
			const oldest = this.earlyUpdates.keys().next().value;
			if (this.earlyUpdates.size > 32 && oldest !== undefined) this.earlyUpdates.delete(oldest);
			return;
		}
		if (!isJobTerminal(existing)) this.applyUpdate(existing, update);
	}

	private applyUpdate(existing: Job, update: JobUpdate): void {
		const fields = {
			progress: update.progress,
			error: update.error,
			...(update.revision ? { revision: update.revision } : {}),
			...(update.skipped ? { skipped: update.skipped } : {}),
			// A compress job's completion names the archive it published.
			...(update.destPath && existing.type === 'compress' ? { destPath: update.destPath } : {})
		};
		const incoming: Job =
			update.state === 'waiting'
				? { ...existing, ...fields, state: update.state, question: update.question }
				: { ...existing, ...fields, state: update.state, question: undefined };
		const job = mergeJob(existing, incoming);
		if (isJobTerminal(job) && !job.completedAt) {
			job.completedAt = new Date().toISOString();
		}
		this.jobs.set(update.jobId, job);
		if (this.markFinished(job)) this.onFinished?.();
	}

	reset(): void {
		this.loadVersion++;
		this.notifiedFinished = new WeakSet();
		this.earlyUpdates.clear();
		for (const id of Array.from(this.waiters.keys())) this.settle(id);
		this.jobs.clear();
		this.recent.clear();
		this.isLoading = false;
		this.error = null;
	}
}

export const jobsStore = new JobsStore();
