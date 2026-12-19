import { listDirectory } from '#lib/api/files.js';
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

function makeKeepBothName(name: string, occupiedNames: ReadonlySet<string>): string {
	const extensionIndex = name.lastIndexOf('.');
	const hasExtension = extensionIndex > 0 && extensionIndex < name.length - 1;
	const stem = hasExtension ? name.slice(0, extensionIndex) : name;
	const extension = hasExtension ? name.slice(extensionIndex) : '';

	for (let copyNumber = 1; copyNumber <= Number.MAX_SAFE_INTEGER; copyNumber++) {
		const candidate = `${stem} (copy ${copyNumber})${extension}`;
		if (!occupiedNames.has(candidate)) return candidate;
	}

	throw new TransferPlanningError(`Could not generate a unique name for “${name}”.`);
}

async function destinationNames(directory: string) {
	return (await listDirectory(directory)).items.map((item) => item.name);
}

export interface SubmitTransfersOptions {
	/** Each job as the server accepts it; this module invents no progress. */
	onJobCreated?: (job: Job) => void;
	/** Checked before each request; a cancelled batch sends no more. */
	stopped?: () => boolean;
	createJob?: typeof createJob;
	destinationNames?: typeof destinationNames;
	chooseConflict?: typeof import('./pairedConflict').chooseConflict;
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

	// Paired and cross-server jobs cannot answer questions. Reserve names
	// across the batch because a queued copy may not appear in a listing yet.
	const paired =
		destination.kind === 'remote' ||
		sources.some((source) => parseRemotePath(source.path).kind === 'remote');
	const occupied = new Set(
		paired ? await (options.destinationNames ?? destinationNames)(destinationDirectory) : []
	);
	const create = options.createJob ?? createJob;
	const jobs: Job[] = [];
	for (const source of sources) {
		if (options.stopped?.()) return { state: 'stopped', jobs };
		let job: Job;
		try {
			let name = source.name;
			const ask = destination.kind === 'local' && parseRemotePath(source.path).kind === 'local';
			if (!ask) {
				const self = source.path === joinVirtualPath(destinationDirectory, name);
				if (self && operation === 'move') continue;
				if (self || occupied.has(name)) {
					const copy = makeKeepBothName(name, occupied);
					if (!self) {
						const choose =
							options.chooseConflict ?? (await import('./pairedConflict')).chooseConflict;
						const choice = await choose(name, copy);
						if (choice === 'cancel') return { state: 'stopped', jobs };
						if (choice === 'skip') continue;
					}
					name = copy;
				}
			}
			if (options.stopped?.()) return { state: 'stopped', jobs };
			occupied.add(name);
			job = await create({
				type: operation,
				sourcePath: source.path,
				destPath: joinVirtualPath(destinationDirectory, name),
				ask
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
