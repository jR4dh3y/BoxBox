/** Indexed folders, for owners. Others get 403 OWNER_REQUIRED. */
import { api } from './client';
import { oneOf, optionalWhole, whole } from './catalogItem';
import { array, boolean, optionalString, record, string } from './parse';

/** What a folder may send to the current processor. */
export const DATA_KINDS = ['text', 'photos', 'scans', 'audio', 'video'] as const;
export type DataKind = (typeof DATA_KINDS)[number];

export type FolderState =
	| { kind: 'indexing'; seen: number }
	| { kind: 'ready' }
	| { kind: 'paused' }
	| { kind: 'unavailable'; reason: string };

/** `network`: other machines write to it; `limit`: the system's watch limit; `unsupported`. */
export type PollReason = 'network' | 'limit' | 'unsupported';

export type FolderWatch =
	{ kind: 'live' } | { kind: 'polling'; reason: PollReason; everyMinutes: number };

export interface IndexedFolder {
	id: number;
	path: string;
	name: string;
	addedBy: string;
	addedAt: string;
	/** False keeps names, sizes and dates only. */
	readContents: boolean;
	state: FolderState;
	watch: FolderWatch;
	files: number;
	/** Files whose contents are still to be read. */
	pending: number;
	scannedAt?: string;
	consent: DataKind[];
}

export interface Exclusion {
	id: number;
	/** `name`: a pattern with * and ? matching any entry's name; `path`: a folder and below. */
	kind: 'name' | 'path';
	value: string;
}

export interface CatalogStatus {
	paused: boolean;
	pollMinutes: number;
	folders: IndexedFolder[];
	exclusions: Exclusion[];
	storage: { settingsBytes: number; catalogBytes: number; thumbnailBytes: number };
}

function parseState(value: unknown): FolderState {
	const state = record(value, 'folder state');
	const kind = oneOf(['indexing', 'ready', 'paused', 'unavailable'] as const, state.kind, 'state');
	switch (kind) {
		case 'indexing':
			return { kind, seen: optionalWhole(state.seen, 'seen count') ?? 0 };
		case 'unavailable':
			return { kind, reason: optionalString(state.reason, 'reason') ?? '' };
		default:
			return { kind };
	}
}

function parseWatch(value: unknown, pollMinutes: number): FolderWatch {
	const watch = record(value, 'folder watch');
	if (oneOf(['live', 'polling'] as const, watch.kind, 'watch') === 'live') return { kind: 'live' };
	return {
		kind: 'polling',
		reason: oneOf(['network', 'limit', 'unsupported'] as const, watch.reason, 'poll reason'),
		everyMinutes: optionalWhole(watch.everyMinutes, 'poll interval') ?? pollMinutes
	};
}

export function parseCatalogStatus(value: unknown): CatalogStatus {
	const body = record(value, 'catalog');
	const pollMinutes = whole(body.pollMinutes, 'poll interval');
	const storage = record(body.storage, 'catalog storage');
	return {
		paused: boolean(body.paused, 'paused flag'),
		pollMinutes,
		folders: array(body.folders, 'indexed folders').map((entry) => {
			const folder = record(entry, 'indexed folder');
			const scannedAt = optionalString(folder.scannedAt, 'scan time');
			return {
				id: whole(folder.id, 'folder id'),
				path: string(folder.path, 'folder path'),
				name: string(folder.name, 'folder name'),
				addedBy: string(folder.addedBy, 'added by'),
				addedAt: string(folder.addedAt, 'added time'),
				readContents: boolean(folder.readContents, 'read contents flag'),
				state: parseState(folder.state),
				watch: parseWatch(folder.watch, pollMinutes),
				files: whole(folder.files, 'file count'),
				pending: whole(folder.pending, 'pending count'),
				...(scannedAt ? { scannedAt } : {}),
				consent: parseKinds(folder.consent)
			};
		}),
		exclusions: array(body.exclusions, 'exclusions').map((entry) => {
			const exclusion = record(entry, 'exclusion');
			return {
				id: whole(exclusion.id, 'exclusion id'),
				kind: oneOf(['name', 'path'] as const, exclusion.kind, 'exclusion kind'),
				value: string(exclusion.value, 'exclusion')
			};
		}),
		storage: {
			settingsBytes: whole(storage.settingsBytes, 'settings size'),
			catalogBytes: whole(storage.catalogBytes, 'catalog size'),
			thumbnailBytes: whole(storage.thumbnailBytes, 'thumbnail size')
		}
	};
}

export function parseKinds(value: unknown): DataKind[] {
	return array(value, 'data kinds').map((kind) => oneOf(DATA_KINDS, kind, 'data kind'));
}

export async function getCatalog(signal?: AbortSignal): Promise<CatalogStatus> {
	return parseCatalogStatus(await api.get<unknown>('/catalog', undefined, signal));
}

/** Refused with 409 for a folder inside or around an indexed one. Without `readContents`, the
 * server picks: names only on network mounts, contents elsewhere. */
export async function addIndexedFolder(path: string, readContents?: boolean): Promise<void> {
	await api.post<unknown>(
		'/catalog/folders',
		readContents === undefined ? { path } : { path, readContents }
	);
}

export async function updateIndexedFolder(
	folder: number,
	change: { readContents: boolean } | { consent: DataKind[] }
): Promise<void> {
	await api.patch<unknown>(`/catalog/folders/${folder}`, change);
}

export async function removeIndexedFolder(folder: number): Promise<void> {
	await api.delete<unknown>(`/catalog/folders/${folder}`);
}

/** One folder, or every folder without one. */
export async function rescanCatalog(folder?: number): Promise<void> {
	await api.post<unknown>('/catalog/rescan', folder === undefined ? {} : { folderId: folder });
}

export async function pauseIndexing(paused: boolean): Promise<void> {
	await api.post<unknown>('/catalog/pause', { paused });
}

export async function addExclusion(kind: Exclusion['kind'], value: string): Promise<void> {
	await api.post<unknown>('/catalog/exclusions', { kind, value });
}

export async function removeExclusion(exclusion: number): Promise<void> {
	await api.delete<unknown>(`/catalog/exclusions/${exclusion}`);
}

/** Deletes the catalog and indexes every folder again; settings and choices stay. */
export async function rebuildCatalog(): Promise<void> {
	await api.post<unknown>('/catalog/rebuild', {});
}

/** Deletes what the processor made from one folder, or all, and withdraws consent. */
export async function forgetProcessed(folder?: number): Promise<void> {
	await api.post<unknown>('/catalog/forget', folder === undefined ? {} : { folderId: folder });
}
