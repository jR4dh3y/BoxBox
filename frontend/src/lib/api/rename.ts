/** Renaming many items at once, and the extension check that comes with it. */
import { api, apiFetch, parseResponse } from './client';
import { oneOf, strings, whole } from './catalogItem';
import { array, boolean, isRecord, optionalString, record, string } from './parse';

export const RENAME_STATUSES = [
	'ready',
	'renamed',
	'unchanged',
	'taken',
	'duplicate',
	'invalid',
	'denied',
	'missing',
	'failed'
] as const;
export type RenameStatus = (typeof RENAME_STATUSES)[number];

export interface RenameResult {
	path: string;
	name: string;
	newPath: string;
	status: RenameStatus;
	/** Why an `invalid` name cannot be used. */
	message?: string;
}

/** The server renames every item or none, so one blocked item leaves them all as they were. */
export type RenameOutcome =
	| { kind: 'done'; items: RenameResult[]; renamed: number }
	| { kind: 'blocked'; items: RenameResult[] };

export interface ContentType {
	path: string;
	/** What the contents are, such as "a JPEG image"; absent when unknown. */
	type?: string;
	/** The usual extensions for the contents, best first, without the dot. */
	extensions: string[];
	/** The current extension names a different known type. */
	mismatch: boolean;
}

function parseResults(value: unknown): RenameResult[] {
	return array(value, 'rename items').map((entry) => {
		const item = record(entry, 'rename item');
		const message = optionalString(item.message, 'rename message');
		return {
			path: string(item.path, 'rename path'),
			name: string(item.name, 'new name'),
			newPath: string(item.newPath, 'new path'),
			status: oneOf(RENAME_STATUSES, item.status, 'rename status'),
			...(message ? { message } : {})
		};
	});
}

/**
 * Each item keeps its folder and takes `name`; up to 5,000 at once. With `dryRun` the server
 * only checks. POST /api/v1/rename
 */
export async function renameMany(
	items: readonly { path: string; name: string }[],
	dryRun: boolean,
	signal?: AbortSignal
): Promise<RenameOutcome> {
	const response = await apiFetch('/rename', {
		method: 'POST',
		body: { items, dryRun },
		signal
	});
	// A blocked rename answers 409 with every item's status; other conflicts are errors.
	if (response.status === 409) {
		const body: unknown = await response
			.clone()
			.json()
			.catch(() => null);
		if (isRecord(body) && Array.isArray(body.items))
			return { kind: 'blocked', items: parseResults(body.items) };
	}
	const body = record(await parseResponse<unknown>(response), 'rename response');
	return {
		kind: 'done',
		items: parseResults(body.items),
		renamed: whole(body.renamed, 'renamed count')
	};
}

/** Reads up to 2,000 files' first bytes. POST /api/v1/content-types */
export async function contentTypes(
	paths: readonly string[],
	signal?: AbortSignal
): Promise<ContentType[]> {
	const body = record(
		await api.post<unknown>('/content-types', { paths }, signal),
		'content types'
	);
	return array(body.items, 'content types').map((entry) => {
		const item = record(entry, 'content type');
		const type = optionalString(item.type, 'content type name');
		return {
			path: string(item.path, 'content path'),
			...(type ? { type } : {}),
			extensions: item.extensions === undefined ? [] : strings(item.extensions, 'extensions'),
			mismatch: boolean(item.mismatch, 'mismatch flag')
		};
	});
}
