import { parseRemotePath, sameSource } from '#lib/api/remotePaths.js';
import { createJob, type Job } from '#lib/api/jobs.js';

export type TransferOperation = 'copy' | 'move';

export interface TransferSource {
	path: string;
	name: string;
	isDir: boolean;
}

export class TransferPlanningError extends Error {
	constructor(message: string) {
		super(message);
		this.name = 'TransferPlanningError';
	}
}

function joinVirtualPath(directory: string, name: string): string {
	if (!directory) return name;
	return directory.endsWith('/') ? `${directory}${name}` : `${directory}/${name}`;
}

function validateSource(source: TransferSource): void {
	if (!source.path || !source.name || source.name === '.' || source.name === '..') {
		throw new TransferPlanningError('A transfer item has an invalid name or path.');
	}
	if (source.name.includes('/') || source.name.includes('\\')) {
		throw new TransferPlanningError(`“${source.name}” is not a valid file name.`);
	}
}

export interface SubmitTransfersOptions {
	/** Each job as the server accepts it; this module invents no progress. */
	onJobCreated?: (job: Job) => void;
	/** Checked before each request; a cancelled batch sends no more. */
	stopped?: () => boolean;
	createJob?: typeof createJob;
}

/** `submitted` means every request was sent; each Job still reports background progress. */
export type TransferSubmission =
	| { state: 'submitted'; jobs: Job[] }
	| { state: 'stopped'; jobs: Job[] }
	| { state: 'failed'; jobs: Job[]; error: unknown };

/**
 * Starts one asking job per item, one request at a time, and stops on the first
 * request error. The server asks about taken names, failures and free space.
 */
export async function submitTransfers(
	operation: TransferOperation,
	sources: readonly TransferSource[],
	destinationDirectory: string,
	options: SubmitTransfersOptions = {}
): Promise<TransferSubmission> {
	const destination = parseRemotePath(destinationDirectory);
	if (
		operation === 'move' &&
		sources.some((source) => !sameSource(parseRemotePath(source.path), destination))
	)
		throw new TransferPlanningError(
			'Moving between servers is unavailable. Copy the items instead.'
		);
	for (const source of sources) validateSource(source);

	const create = options.createJob ?? createJob;
	const jobs: Job[] = [];
	for (const source of sources) {
		if (options.stopped?.()) return { state: 'stopped', jobs };
		let job: Job;
		try {
			job = await create({
				type: operation,
				sourcePath: source.path,
				destPath: joinVirtualPath(destinationDirectory, source.name),
				ask: true
			});
		} catch (error) {
			return { state: 'failed', jobs, error };
		}
		jobs.push(job);
		options.onJobCreated?.(job);
		if (job.state === 'failed')
			return {
				state: 'failed',
				jobs,
				error: new Error(job.error ?? 'The background job could not be queued.')
			};
	}
	return { state: 'submitted', jobs };
}
