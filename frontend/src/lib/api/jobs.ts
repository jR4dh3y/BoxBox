import { isLocalDesktop } from './desktop';
/**
 * Job API module for background job operations
 */

import { api } from './client';
import { parseJobQuestion, type JobQuestion } from './jobQuestions';
import { array, optionalByteCount, optionalString, record, string } from './parse';
import {
	collectRemote,
	number,
	parseRemotePath,
	pathEndpoint,
	qualifyPath,
	remoteSource,
	sameSource,
	sourceEndpoint,
	type PathReference
} from './remotePaths';

/**
 * Job types for background operations
 */
const JOB_TYPES = ['copy', 'move', 'delete', 'chmod', 'compress'] as const;
export type JobType = (typeof JOB_TYPES)[number];

/**
 * Job states; `waiting` is an asking copy or move paused on its question
 */
const JOB_STATES = ['pending', 'running', 'waiting', 'completed', 'failed', 'cancelled'] as const;
export type JobState = (typeof JOB_STATES)[number];

export function isJobState(value: unknown): value is JobState {
	return JOB_STATES.some((state) => state === value);
}

/** Only a waiting job has a question. */
type JobStatus =
	| { state: Exclude<JobState, 'waiting'>; question?: never }
	| { state: 'waiting'; question: JobQuestion };

/**
 * Job progress pushed over the WebSocket; a waiting update carries the question
 */
export type JobUpdate = {
	jobId: string;
	progress: number;
	/** Grows with every change on the server; older servers omit it. */
	revision?: number;
	error?: string;
	skipped?: number;
	/** A compress job's archive: the name it was published at once the job completes. */
	destPath?: string;
} & JobStatus;

interface JobFields {
	id: string;
	progress: number;
	/** Grows with every change on the server; older servers and desktop transfers omit it. */
	revision?: number;
	/** Bytes the job copies, once known; servers before byte progress omit it. */
	bytesTotal?: number;
	sourcePath: string;
	error?: string;
	/** Items left as they were: those an answer left out of a copy or move, and those a chmod could not change. */
	skipped?: number;
	createdAt: string;
	startedAt?: string;
	completedAt?: string;
}

/** What the job works on: a compress job archives several items into one new file. */
type JobKind =
	| { type: Exclude<JobType, 'compress'>; destPath?: string }
	/**
	 * `sourcePath` is the first of `sourcePaths`. `destPath` is the archive: the name that was free
	 * when the job started, and the one it was published at once the job completes.
	 */
	| { type: 'compress'; sourcePaths: string[]; destPath: string };

/**
 * Job information
 */
export type Job = JobFields & JobKind & JobStatus;

export type WaitingJob = Extract<Job, { state: 'waiting' }>;

/**
 * Job list response
 */
export interface JobListResponse {
	jobs: Job[];
}

/**
 * Create job request: a copy or move has a destination, a chmod the bits it applies.
 */
export type CreateJobRequest =
	| {
			type: 'copy' | 'move';
			sourcePath: string;
			destPath: string;
			/**
			 * Ask about taken names, failures and space instead of failing.
			 * Only the server that served this app is sent it: a paired server may predate it.
			 */
			ask?: boolean;
	  }
	| { type: 'delete'; sourcePath: string }
	| { type: 'chmod'; sourcePath: string; mode: number };

/**
 * Success message response
 */
interface MessageResponse {
	message: string;
}

export function parseJob(value: unknown, source: PathReference): Job {
	const job = record(value, 'job');
	const type = JOB_TYPES.find((known) => known === job.type);
	if (!type) throw new Error('Invalid job type');
	const state = job.state;
	if (!isJobState(state)) throw new Error('Invalid job state');
	const destination = optionalString(job.destPath, 'job destination');
	const skipped = optionalByteCount(job.skipped, 'skipped count');
	const revision = optionalByteCount(job.revision, 'job revision');
	const fields: JobFields = {
		id: qualifyPath(source, string(job.id, 'job ID')),
		progress: number(job.progress, 'job progress'),
		...(revision ? { revision } : {}),
		...(job.bytesTotal != null ? { bytesTotal: number(job.bytesTotal, 'job size') } : {}),
		...(skipped ? { skipped } : {}),
		sourcePath: qualifyPath(source, string(job.sourcePath, 'job source')),
		...(job.error != null ? { error: optionalString(job.error, 'job error') } : {}),
		createdAt: string(job.createdAt, 'created time'),
		...(job.startedAt != null ? { startedAt: optionalString(job.startedAt, 'start time') } : {}),
		...(job.completedAt != null
			? { completedAt: optionalString(job.completedAt, 'completion time') }
			: {})
	};
	let kind: JobKind;
	if (type === 'compress') {
		if (!destination) throw new Error('Invalid compress destination');
		const sourcePaths = array(job.sourcePaths, 'job sources').map((path) =>
			qualifyPath(source, string(path, 'job source'))
		);
		kind = { type, sourcePaths, destPath: qualifyPath(source, destination) };
	} else {
		kind = { type, ...(destination ? { destPath: qualifyPath(source, destination) } : {}) };
	}
	const status: JobStatus =
		state === 'waiting' ? { state, question: parseJobQuestion(job.question) } : { state };
	return { ...fields, ...kind, ...status };
}

export function parseJobs(value: unknown, source: PathReference): Job[] {
	return array(record(value, 'jobs response').jobs, 'jobs').map((job) => parseJob(job, source));
}

const LOCAL: PathReference = { kind: 'local', path: '' };

async function transferJobs(): Promise<Job[]> {
	if (!isLocalDesktop()) return [];
	try {
		return parseJobs(await api.get<unknown>('/desktop/transfers'), LOCAL);
	} catch {
		return [];
	}
}

export function jobEndpoint(id: string): string {
	return id.startsWith('transfer-')
		? `/desktop/transfers/${encodeURIComponent(id)}`
		: pathEndpoint(id, '/jobs');
}

/**
 * List all jobs
 * GET /api/v1/jobs
 */
export async function listJobs(): Promise<JobListResponse> {
	const [local, remote, transfers] = await Promise.all([
		api.get<unknown>('/jobs').then((value) => parseJobs(value, LOCAL)),
		collectRemote(async (server) =>
			parseJobs(
				await api.get<unknown>(sourceEndpoint(remoteSource(server), '/jobs')),
				remoteSource(server)
			)
		),
		transferJobs()
	]);
	return { jobs: [...local, ...remote, ...transfers] };
}

/**
 * Get a specific job by ID
 * GET /api/v1/jobs/:id
 */
export async function getJob(jobId: string, signal?: AbortSignal): Promise<Job> {
	return parseJob(
		await api.get<unknown>(jobEndpoint(jobId), undefined, signal),
		parseRemotePath(jobId)
	);
}

/**
 * Create a new background job
 * POST /api/v1/jobs
 */
export async function createJob(request: CreateJobRequest, signal?: AbortSignal): Promise<Job> {
	const source = parseRemotePath(request.sourcePath);
	const destination = 'destPath' in request ? parseRemotePath(request.destPath) : undefined;
	if (destination && !sameSource(source, destination)) {
		if (request.type === 'move')
			throw new Error('Moving between servers is unavailable. Copy the items instead.');
		if (request.type !== 'copy') throw new Error('Only a copy can cross servers');
		// Copies between servers cannot ask; they keep failing on the first problem.
		const transfer = {
			type: request.type,
			sourcePath: request.sourcePath,
			destPath: request.destPath
		};
		return parseJob(await api.post<unknown>('/desktop/transfers', transfer, signal), LOCAL);
	}
	return parseJob(
		await api.post<unknown>(
			sourceEndpoint(source, '/jobs'),
			{
				...request,
				sourcePath: source.path,
				...(destination ? { destPath: destination.path } : {}),
				// JSON leaves out an undefined field.
				ask: source.kind === 'local' && 'ask' in request ? request.ask : undefined
			},
			signal
		),
		source
	);
}

/**
 * Create a copy job
 */
export async function createCopyJob(sourcePath: string, destPath: string): Promise<Job> {
	return createJob({ type: 'copy', sourcePath, destPath });
}

/**
 * Create a move job
 */
export async function createMoveJob(sourcePath: string, destPath: string): Promise<Job> {
	return createJob({ type: 'move', sourcePath, destPath });
}

/**
 * Create a delete job
 */
export async function createDeleteJob(sourcePath: string, signal?: AbortSignal): Promise<Job> {
	return createJob({ type: 'delete', sourcePath }, signal);
}

/**
 * Give everything inside a folder the folder's permission bits
 */
export async function createChmodJob(
	folder: string,
	mode: number,
	signal?: AbortSignal
): Promise<Job> {
	return createJob({ type: 'chmod', sourcePath: folder, mode }, signal);
}

/**
 * Archive items into one new ZIP in `folder`, on the items' own server. The server names the
 * archive; the job's `destPath` says where it went.
 */
export async function createCompressJob(
	sourcePaths: readonly string[],
	folder: string,
	signal?: AbortSignal
): Promise<Job> {
	const destination = parseRemotePath(folder);
	const sources = sourcePaths.map(parseRemotePath);
	if (!sources.length || sources.some((source) => !sameSource(source, destination)))
		throw new Error('Compress items into a folder on their own server.');
	return parseJob(
		await api.post<unknown>(
			sourceEndpoint(destination, '/jobs'),
			{
				type: 'compress',
				sourcePaths: sources.map((source) => source.path),
				destPath: destination.path
			},
			signal
		),
		destination
	);
}

/**
 * Cancel a running job
 * DELETE /api/v1/jobs/:id
 */
export async function cancelJob(jobId: string): Promise<MessageResponse> {
	const value = record(await api.delete<unknown>(jobEndpoint(jobId)), 'cancel response');
	return { message: string(value.message, 'message') };
}

/**
 * Check if a job is in a terminal state
 */
export function isJobTerminal(job: Job): boolean {
	return job.state === 'completed' || job.state === 'failed' || job.state === 'cancelled';
}

/**
 * Check if a job is active (pending, running or waiting for an answer)
 */
export function isJobActive(job: Job): boolean {
	return job.state === 'pending' || job.state === 'running' || job.state === 'waiting';
}
