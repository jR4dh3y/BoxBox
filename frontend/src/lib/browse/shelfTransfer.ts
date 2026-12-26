/**
 * Shelf transfer execution: rechecks live existence/access, validates destination,
 * starts and tracks server copy/move jobs, removes succeeded items, and retains failures for retry.
 */

import { getFileInfo } from '#lib/api/files.js';
import { createJob, isJobTerminal, type Job } from '#lib/api/jobs.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';
import { jobsStore } from '#lib/stores/jobs.svelte.js';
import { shelfStore, type ShelfItem } from '#lib/stores/shelf.svelte.js';

export interface ShelfExecutionSummary {
	succeeded: number;
	failed: number;
	errors: string[];
}

function isDescendantOrSelf(source: string, destFolder: string): boolean {
	const s = source.replace(/^\/+|\/+$/g, '');
	const d = destFolder.replace(/^\/+|\/+$/g, '');
	return d === s || d.startsWith(`${s}/`);
}

function waitForJob(job: Job, signal: AbortSignal): Promise<Job | undefined> {
	const current = jobsStore.jobs.get(job.id) ?? job;
	if (isJobTerminal(current)) return Promise.resolve(current);
	if (signal.aborted) return Promise.resolve(undefined);

	return new Promise((resolve) => {
		const finish = (done?: Job) => {
			signal.removeEventListener('abort', onAbort);
			resolve(done);
		};
		const onAbort = () => {
			const set = jobsStore.waiters.get(job.id);
			if (set) {
				set.delete(finish);
				if (set.size === 0) jobsStore.waiters.delete(job.id);
			}
			finish(undefined);
		};
		let set = jobsStore.waiters.get(job.id);
		if (!set) {
			set = new Set();
			jobsStore.waiters.set(job.id, set);
		}
		set.add(finish);
		signal.addEventListener('abort', onAbort, { once: true });
	});
}

function mergeShelfResults(
	succeededKeys: ReadonlySet<string>,
	failedErrors: Readonly<Record<string, string>>
): void {
	const next: ShelfItem[] = [];
	for (const item of shelfStore.items) {
		if (succeededKeys.has(item.key)) continue;
		const error = failedErrors[item.key];
		next.push(error !== undefined ? { ...item, error } : item);
	}
	shelfStore.replaceItems(next);
	if (next.length === 0) shelfStore.open = false;
}

export async function executeShelfTransfer(
	mode: 'copy' | 'move',
	destFolder: string,
	destReadOnly: boolean
): Promise<ShelfExecutionSummary> {
	if (shelfStore.busy || shelfStore.items.length === 0) {
		return { succeeded: 0, failed: 0, errors: [] };
	}
	const snapshot = [...shelfStore.items];
	if (!destFolder) {
		return {
			succeeded: 0,
			failed: snapshot.length,
			errors: ['Open a destination folder before copying or moving shelved items.']
		};
	}
	if (destReadOnly) {
		const reason = 'Destination folder is read-only.';
		const failedErrors: Record<string, string> = {};
		for (const item of snapshot) failedErrors[item.key] = reason;
		mergeShelfResults(new Set(), failedErrors);
		return { succeeded: 0, failed: snapshot.length, errors: [reason] };
	}

	const signal = browseRequests.sessionSignal;
	shelfStore.setBusy(true);
	const succeededKeys = new Set<string>();
	const failedErrors: Record<string, string> = {};
	const errors: string[] = [];

	try {
		for (const item of snapshot) {
			if (signal.aborted) {
				return { succeeded: succeededKeys.size, failed: errors.length, errors };
			}
			if (item.isDir && isDescendantOrSelf(item.path, destFolder)) {
				const reason = `Cannot ${mode} "${item.name}" into itself or one of its subfolders.`;
				failedErrors[item.key] = reason;
				errors.push(reason);
				continue;
			}
			if (mode === 'move' && item.sourceFolder === destFolder) {
				const reason = `"${item.name}" is already in this folder.`;
				failedErrors[item.key] = reason;
				errors.push(reason);
				continue;
			}

			try {
				await getFileInfo(item.path, signal);
			} catch (err) {
				if (signal.aborted) {
					return { succeeded: succeededKeys.size, failed: errors.length, errors };
				}
				const reason =
					err instanceof Error
						? err.message
						: `"${item.name}" is no longer available or accessible.`;
				failedErrors[item.key] = reason;
				errors.push(reason);
				continue;
			}

			const destPath = `${destFolder}/${item.name}`;
			try {
				const job = await createJob(
					{
						type: mode,
						sourcePath: item.path,
						destPath,
						ask: true
					},
					signal
				);
				if (signal.aborted) {
					return { succeeded: succeededKeys.size, failed: errors.length, errors };
				}
				jobsStore.upsertJob(job);
				const finalJob = await waitForJob(job, signal);
				if (signal.aborted) {
					return { succeeded: succeededKeys.size, failed: errors.length, errors };
				}
				if (finalJob?.state === 'completed') {
					succeededKeys.add(item.key);
				} else {
					const reason =
						finalJob?.error ||
						(finalJob?.state === 'cancelled'
							? `Cancelled ${mode} of "${item.name}".`
							: `Failed to ${mode} "${item.name}".`);
					failedErrors[item.key] = reason;
					errors.push(reason);
				}
			} catch (err) {
				if (signal.aborted) {
					return { succeeded: succeededKeys.size, failed: errors.length, errors };
				}
				const reason = err instanceof Error ? err.message : `Failed to ${mode} "${item.name}".`;
				failedErrors[item.key] = reason;
				errors.push(reason);
			}
		}

		if (!signal.aborted) {
			mergeShelfResults(succeededKeys, failedErrors);
			if (succeededKeys.size > 0) void browseRequests.changed(destFolder);
		}
		return { succeeded: succeededKeys.size, failed: Object.keys(failedErrors).length, errors };
	} finally {
		if (!signal.aborted) shelfStore.setBusy(false);
	}
}
