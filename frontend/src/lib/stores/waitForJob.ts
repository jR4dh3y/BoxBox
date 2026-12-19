import { isJobTerminal, type Job } from '#lib/api/jobs.js';
import { jobsStore } from './jobs.svelte';

/** A job the store stopped knowing before it ended, as when the server restarted or the session changed. */
export class JobLostError extends Error {
	constructor() {
		super('The job was lost, for example after a server restart');
		this.name = 'JobLostError';
	}
}

/** Loaded with the first action that needs a job result. */
export function waitForJob(id: string, signal: AbortSignal): Promise<Job> {
	const current = jobsStore.jobs.get(id);
	if (!current) return Promise.reject(new JobLostError());
	if (isJobTerminal(current)) return Promise.resolve(current);
	return new Promise((resolve, reject) => {
		signal.throwIfAborted();
		const waiters = jobsStore.waiters.get(id) ?? new Set<(job?: Job) => void>();
		const notify = (job?: Job) => {
			signal.removeEventListener('abort', abort);
			if (job) resolve(job);
			else reject(new JobLostError());
		};
		const abort = () => {
			waiters.delete(notify);
			if (!waiters.size) jobsStore.waiters.delete(id);
			reject(signal.reason);
		};
		waiters.add(notify);
		jobsStore.waiters.set(id, waiters);
		signal.addEventListener('abort', abort, { once: true });
	});
}
