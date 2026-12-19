/**
 * The signed-in account's recently used files, kept by its server.
 */

import { api } from './client';
import { parseFile, type FileInfo } from './files';
import { array, record, string } from './parse';
import type { PathReference } from './remotePaths';

export interface RecentFile extends FileInfo {
	/** When the account last opened, saved or uploaded it. */
	usedAt: string;
}

const LOCAL: PathReference = { kind: 'local', path: '' };

/** Up to 200 files that still exist, newest first. GET /api/v1/recent */
export async function listRecentFiles(signal?: AbortSignal): Promise<RecentFile[]> {
	const body = record(await api.get<unknown>('/recent', undefined, signal), 'recent files');
	return array(body.files, 'recent files').map((value) => ({
		...parseFile(value, LOCAL),
		usedAt: string(record(value, 'recent file').usedAt, 'used time')
	}));
}

/** Marks 1 to 200 files as used now; the last path is the newest. POST /api/v1/recent */
export async function recordRecentFiles(
	paths: readonly string[],
	signal?: AbortSignal
): Promise<void> {
	await api.post<unknown>('/recent', { paths }, signal);
}

/** DELETE /api/v1/recent */
export async function clearRecentFiles(signal?: AbortSignal): Promise<void> {
	await api.delete<unknown>('/recent', undefined, signal);
}
