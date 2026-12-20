import { createJob, getJob, isJobTerminal } from '#lib/api/jobs.js';
import { jobsStore } from '#lib/stores/jobs.svelte.js';
import { unusedName } from './names.js';

function pause(milliseconds: number, signal: AbortSignal): Promise<void> {
	signal.throwIfAborted();
	return new Promise((resolve, reject) => {
		const stop = () => {
			clearTimeout(timer);
			reject(signal.reason);
		};
		const timer = setTimeout(() => {
			signal.removeEventListener('abort', stop);
			resolve();
		}, milliseconds);
		signal.addEventListener('abort', stop, { once: true });
	});
}

/**
 * Copies a template into `folder` as `name`, or `name 2`, `name 3`, … when that is taken, and
 * resolves with the copy's path once its job completes. A copy job never replaces an item, so a
 * name taken since the folder was read fails instead of overwriting it.
 */
export async function copyTemplate(
	template: { path: string; isDir: boolean },
	folder: string,
	taken: (name: string) => boolean,
	signal: AbortSignal
): Promise<string> {
	const name = unusedName(
		template.path.slice(template.path.lastIndexOf('/') + 1),
		template.isDir,
		taken
	);
	const destination = `${folder}/${name}`;
	// The signal is the sign-in that chose the template; once it ends, no copy is made.
	signal.throwIfAborted();
	let job = await createJob(
		{ type: 'copy', sourcePath: template.path, destPath: destination },
		signal
	);
	jobsStore.upsertJob(job);
	// Templates are small; the first checks come quickly, then back off.
	for (let delay = 100; !isJobTerminal(job); delay = Math.min(delay * 2, 1000)) {
		await pause(delay, signal);
		job = await getJob(job.id, signal);
		jobsStore.upsertJob(job);
	}
	if (job.state !== 'completed') throw new Error(job.error || 'The template could not be copied');
	return destination;
}
