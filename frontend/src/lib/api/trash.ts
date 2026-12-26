/**
 * Bounded per-server Trash API client.
 */

import { apiRequest } from './client';

export interface ServerTrashItem {
	id: string;
	mountName: string;
	originalPath: string;
	name: string;
	isDir: boolean;
	size: number;
	deletedBy: string;
	deletedAt: string;
	expiresAt: string;
}

export interface TrashUnavailableOp {
	path: string;
	size?: number;
	reason: string;
}

export interface TrashMoveResult {
	items: ServerTrashItem[];
	recoveryUnavailable?: TrashUnavailableOp[];
}

export type TrashRestoreConflict = 'fail' | 'keep_both' | 'replace';

export interface TrashRestoreResult {
	id: string;
	restoredPath: string;
	renamed: boolean;
}

export async function listServerTrash(signal?: AbortSignal): Promise<{ items: ServerTrashItem[] }> {
	const raw = await apiRequest<{ items: ServerTrashItem[] }>('/trash', { signal });
	return { items: Array.isArray(raw.items) ? raw.items : [] };
}

export async function moveToServerTrash(
	paths: string[],
	signal?: AbortSignal
): Promise<TrashMoveResult> {
	const raw = await apiRequest<TrashMoveResult>('/trash', {
		method: 'POST',
		body: { paths },
		signal
	});
	return {
		items: Array.isArray(raw.items) ? raw.items : [],
		recoveryUnavailable: Array.isArray(raw.recoveryUnavailable) ? raw.recoveryUnavailable : []
	};
}

export function restoreServerTrash(
	id: string,
	conflict: TrashRestoreConflict = 'fail'
): Promise<TrashRestoreResult> {
	return apiRequest<TrashRestoreResult>('/trash/restore', {
		method: 'POST',
		body: { id, conflict }
	});
}

export function deleteServerTrashItem(id: string): Promise<void> {
	return apiRequest<void>(`/trash/${encodeURIComponent(id)}`, { method: 'DELETE' });
}

export function emptyServerTrash(): Promise<{ removed: number }> {
	return apiRequest<{ removed: number }>('/trash/empty', { method: 'POST' });
}
