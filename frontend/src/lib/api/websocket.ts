/**
 * WebSocket messages sent by the server, parsed from raw frames
 */

import { parseJobQuestion } from './jobQuestions';
import { isJobState, type JobUpdate } from './jobs';
import { isRecord, optionalByteCount } from './parse';

export type WSServerMessage =
	| { type: 'job_update' | 'job_complete'; payload: JobUpdate }
	| { type: 'storage_changed' | 'catalog_changed' | 'catalog_status'; payload: { version: number } }
	| { type: 'access_changed'; payload: { username: string } }
	| { type: 'session_revoked'; payload: { reason: string } }
	| { type: 'error'; payload: { message: string } }
	| { type: 'pong' };

function parseJobUpdate(payload: unknown): JobUpdate | null {
	if (!isRecord(payload)) return null;
	const { jobId, state, progress, error, destPath } = payload;
	if (
		typeof jobId !== 'string' ||
		!isJobState(state) ||
		typeof progress !== 'number' ||
		!Number.isInteger(progress) ||
		progress < 0 ||
		progress > 100
	) {
		return null;
	}
	try {
		const skipped = optionalByteCount(payload.skipped, 'skipped count');
		const revision = optionalByteCount(payload.revision, 'job revision');
		const fields = {
			jobId,
			progress,
			...(revision ? { revision } : {}),
			error: typeof error === 'string' ? error : undefined,
			...(skipped ? { skipped } : {}),
			...(typeof destPath === 'string' && destPath ? { destPath } : {})
		};
		return state === 'waiting'
			? { ...fields, state, question: parseJobQuestion(payload.question) }
			: { ...fields, state };
	} catch {
		return null;
	}
}

/** Returns null for malformed JSON, an unknown type, or a payload of the wrong shape. */
export function parseServerMessage(text: string): WSServerMessage | null {
	let value: unknown;
	try {
		value = JSON.parse(text);
	} catch {
		return null;
	}
	if (!isRecord(value)) return null;

	const { type, payload } = value;
	switch (type) {
		case 'job_update':
		case 'job_complete': {
			const update = parseJobUpdate(payload);
			return update ? { type, payload: update } : null;
		}
		case 'storage_changed':
		case 'catalog_changed':
		case 'catalog_status':
			return isRecord(payload) && typeof payload.version === 'number'
				? { type, payload: { version: payload.version } }
				: { type, payload: { version: 0 } };
		case 'access_changed':
			return isRecord(payload) && typeof payload.username === 'string'
				? { type, payload: { username: payload.username } }
				: { type, payload: { username: '' } };
		case 'session_revoked':
			return isRecord(payload) && typeof payload.reason === 'string'
				? { type, payload: { reason: payload.reason } }
				: { type, payload: { reason: 'Your session was revoked.' } };
		case 'error':
			return isRecord(payload) && typeof payload.message === 'string'
				? { type, payload: { message: payload.message } }
				: null;
		case 'pong':
			return { type };
		default:
			return null;
	}
}
