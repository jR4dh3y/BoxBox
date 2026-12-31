/**
 * The gallery, smart folders and collections. Every item was opened as the signed-in account
 * just before the server answered, so nothing here is cached around it.
 */
import { api } from './client';
import {
	ITEM_KINDS,
	oneOf,
	optionalWhole,
	parseCatalogItem,
	strings,
	whole,
	type CatalogItem,
	type ItemKind
} from './catalogItem';
import { array, boolean, nonEmptyString, optionalString, record, string } from './parse';

/** Local calendar days, either end open, or the last few days up to today. */
export type DayRange = { from?: string; to?: string } | { lastDays: number };

export const LIBRARY_SORTS = ['date', 'modified', 'name', 'size', 'relevance'] as const;
export type LibrarySort = (typeof LIBRARY_SORTS)[number];

/** A filter over cataloged files; every field narrows it, and none lists every file. */
export interface LibraryQuery {
	/** Virtual folders to list from; none means every indexed folder the account can see. */
	scope?: string[];
	/** Words in the name or inside the file. */
	text?: string;
	kinds?: ItemKind[];
	/** Matches the item's `date`. */
	date?: DayRange;
	modified?: DayRange;
	size?: { min?: number; max?: number };
	camera?: string;
	/** Without the dot. */
	extensions?: string[];
	includeHidden?: boolean;
	sort?: LibrarySort;
	order?: 'asc' | 'desc';
}

export interface LibraryPage {
	items: CatalogItem[];
	/** Pass back for the following page; absent on the last. */
	next?: string;
}

export interface MonthCount {
	/** `YYYY-MM`. */
	month: string;
	count: number;
}

export interface SmartFolder {
	id: string;
	name: string;
	query: LibraryQuery;
	/** Files matching now, counted by BoxBox grants as the gallery's months are. */
	count: number;
	/** Up to four of its items the account can open, in the folder's order. */
	cover: CatalogItem[];
	createdAt: string;
	updatedAt: string;
}

export interface Collection {
	id: string;
	name: string;
	count: number;
	/** Up to four of its items the account can open, newest added first. */
	cover: CatalogItem[];
	createdAt: string;
	updatedAt: string;
}

export interface CollectionContents {
	collection: Collection;
	items: CatalogItem[];
	/** Items that are gone or that the account can no longer open. */
	missing: string[];
}

/** An indexed folder as the account reaches it; reasons stay with the owners' settings. */
export interface LibraryFolder {
	path: string;
	name: string;
	state: { kind: 'indexing'; seen: number } | { kind: 'ready' | 'paused' | 'unavailable' };
}

/** The indexed folders the account can see. GET /library/folders */
export async function listLibraryFolders(signal?: AbortSignal): Promise<LibraryFolder[]> {
	const body = record(await api.get<unknown>('/library/folders', undefined, signal), 'folders');
	return array(body.folders, 'indexed folders').map((value) => {
		const folder = record(value, 'indexed folder');
		const state = record(folder.state, 'folder state');
		const kind = oneOf(
			['indexing', 'ready', 'paused', 'unavailable'] as const,
			state.kind,
			'state'
		);
		return {
			path: string(folder.path, 'folder path'),
			name: string(folder.name, 'folder name'),
			state:
				kind === 'indexing'
					? { kind, seen: optionalWhole(state.seen, 'seen count') ?? 0 }
					: { kind }
		};
	});
}

function parseDayRange(value: unknown, label: string): DayRange | undefined {
	if (value === undefined || value === null) return undefined;
	const range = record(value, label);
	const lastDays = optionalWhole(range.lastDays, label);
	if (lastDays) return { lastDays };
	const from = optionalString(range.from, label);
	const to = optionalString(range.to, label);
	return { ...(from ? { from } : {}), ...(to ? { to } : {}) };
}

/** A smart folder's saved filter, as the server keeps it. */
export function parseLibraryQuery(value: unknown): LibraryQuery {
	const fields = record(value, 'query');
	const query: LibraryQuery = {};
	if (fields.scope !== undefined) query.scope = strings(fields.scope, 'scope');
	const text = optionalString(fields.text, 'query text');
	if (text) query.text = text;
	if (fields.kinds !== undefined)
		query.kinds = array(fields.kinds, 'kinds').map((kind) => oneOf(ITEM_KINDS, kind, 'kind'));
	const date = parseDayRange(fields.date, 'date range');
	if (date) query.date = date;
	const modified = parseDayRange(fields.modified, 'modified range');
	if (modified) query.modified = modified;
	if (fields.size !== undefined && fields.size !== null) {
		const size = record(fields.size, 'size range');
		const min = optionalWhole(size.min, 'smallest size');
		const max = optionalWhole(size.max, 'largest size');
		query.size = { ...(min ? { min } : {}), ...(max ? { max } : {}) };
	}
	const camera = optionalString(fields.camera, 'camera');
	if (camera) query.camera = camera;
	if (fields.extensions !== undefined) query.extensions = strings(fields.extensions, 'extensions');
	if (fields.includeHidden !== undefined && boolean(fields.includeHidden, 'hidden flag'))
		query.includeHidden = true;
	if (fields.sort !== undefined && fields.sort !== '')
		query.sort = oneOf(LIBRARY_SORTS, fields.sort, 'sort');
	if (fields.order !== undefined && fields.order !== '')
		query.order = oneOf(['asc', 'desc'] as const, fields.order, 'order');
	return query;
}

function parsePage(value: unknown, label: string): LibraryPage {
	const body = record(value, label);
	const next = optionalString(body.next, 'next page');
	return {
		items: array(body.items, label).map((item) => parseCatalogItem(item)),
		...(next ? { next } : {})
	};
}

function parseCover(value: unknown): CatalogItem[] {
	return array(value, 'cover').map((item) => parseCatalogItem(item));
}

function parseSmartFolder(value: unknown): SmartFolder {
	const folder = record(value, 'smart folder');
	return {
		id: nonEmptyString(folder.id, 'smart folder id'),
		name: string(folder.name, 'smart folder name'),
		query: parseLibraryQuery(folder.query),
		count: whole(folder.count, 'smart folder count'),
		cover: parseCover(folder.cover),
		createdAt: string(folder.createdAt, 'created time'),
		updatedAt: string(folder.updatedAt, 'updated time')
	};
}

function parseCollection(value: unknown): Collection {
	const collection = record(value, 'collection');
	return {
		id: nonEmptyString(collection.id, 'collection id'),
		name: string(collection.name, 'collection name'),
		count: whole(collection.count, 'collection count'),
		cover: parseCover(collection.cover),
		createdAt: string(collection.createdAt, 'created time'),
		updatedAt: string(collection.updatedAt, 'updated time')
	};
}

const id = (value: string) => encodeURIComponent(value);

/** One page of cataloged files, newest first unless the query sorts otherwise. POST /library/query */
export async function queryLibrary(
	query: LibraryQuery,
	cursor: string | undefined,
	limit: number,
	signal?: AbortSignal
): Promise<LibraryPage> {
	return parsePage(
		await api.post<unknown>('/library/query', { query, cursor: cursor ?? '', limit }, signal),
		'library items'
	);
}

/** The query's files per month, newest first. POST /library/timeline */
export async function libraryTimeline(
	query: LibraryQuery,
	signal?: AbortSignal
): Promise<MonthCount[]> {
	const body = record(await api.post<unknown>('/library/timeline', { query }, signal), 'timeline');
	return array(body.months, 'months').map((value) => {
		const month = record(value, 'month');
		return {
			month: string(month.month, 'month name'),
			count: whole(month.count, 'month count')
		};
	});
}

export async function listSmartFolders(signal?: AbortSignal): Promise<SmartFolder[]> {
	const body = record(await api.get<unknown>('/smart-folders', undefined, signal), 'smart folders');
	return array(body.smartFolders, 'smart folders').map(parseSmartFolder);
}

export async function createSmartFolder(name: string, query: LibraryQuery): Promise<SmartFolder> {
	return parseSmartFolder(await api.post<unknown>('/smart-folders', { name, query }));
}

export async function updateSmartFolder(
	folder: string,
	change: { name: string } | { query: LibraryQuery } | { name: string; query: LibraryQuery }
): Promise<SmartFolder> {
	return parseSmartFolder(await api.patch<unknown>(`/smart-folders/${id(folder)}`, change));
}

export async function deleteSmartFolder(folder: string): Promise<void> {
	await api.delete<unknown>(`/smart-folders/${id(folder)}`);
}

export async function smartFolderItems(
	folder: string,
	cursor: string | undefined,
	limit: number,
	signal?: AbortSignal
): Promise<LibraryPage & { smartFolder: SmartFolder }> {
	const value = await api.get<unknown>(
		`/smart-folders/${id(folder)}/items`,
		{ cursor, limit },
		signal
	);
	return {
		...parsePage(value, 'smart folder items'),
		smartFolder: parseSmartFolder(record(value, 'smart folder items').smartFolder)
	};
}

export async function listCollections(signal?: AbortSignal): Promise<Collection[]> {
	const body = record(await api.get<unknown>('/collections', undefined, signal), 'collections');
	return array(body.collections, 'collections').map(parseCollection);
}

/** Up to 1,000 paths; each must open as the account. */
export async function createCollection(name: string, paths: string[]): Promise<Collection> {
	return parseCollection(await api.post<unknown>('/collections', { name, paths }));
}

export async function renameCollection(collection: string, name: string): Promise<void> {
	await api.patch<unknown>(`/collections/${id(collection)}`, { name });
}

export async function deleteCollection(collection: string): Promise<void> {
	await api.delete<unknown>(`/collections/${id(collection)}`);
}

export async function collectionItems(
	collection: string,
	signal?: AbortSignal
): Promise<CollectionContents> {
	const body = record(
		await api.get<unknown>(`/collections/${id(collection)}/items`, undefined, signal),
		'collection items'
	);
	return {
		collection: parseCollection(body.collection),
		items: array(body.items, 'collection items').map((item) => parseCatalogItem(item)),
		missing: strings(body.missing, 'missing items')
	};
}

/** How many of the paths were new to the collection. Up to 1,000 at once. */
export async function addToCollection(collection: string, paths: string[]): Promise<number> {
	const body = record(
		await api.post<unknown>(`/collections/${id(collection)}/items`, { paths }),
		'added items'
	);
	return whole(body.added, 'added count');
}

export async function removeFromCollection(collection: string, paths: string[]): Promise<number> {
	const body = record(
		await api.post<unknown>(`/collections/${id(collection)}/items/remove`, { paths }),
		'removed items'
	);
	return whole(body.removed, 'removed count');
}
