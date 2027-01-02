/**
 * What bulk rename asks the server before it renames: what each file's contents are, the
 * capture dates the catalog knows, and a dry run of the names.
 */
import { isCatalogItem } from '#lib/api/catalogItem.js';
import type { FileInfo } from '#lib/api/files.js';
import { queryLibrary } from '#lib/api/library.js';
import { contentTypes, renameMany, type ContentType, type RenameResult } from '#lib/api/rename.js';
import { parentFolder } from '#lib/browse/details.js';

export interface CatalogDates {
	date: string;
	takenAt?: string;
}

export const NO_RESULTS: ReadonlyMap<string, RenameResult> = new Map();
export const NO_CONTENTS: ReadonlyMap<string, ContentType> = new Map();
export const NO_DATES: ReadonlyMap<string, CatalogDates> = new Map();

/** The server reads up to 2,000 files' first bytes at once. */
const CONTENT_BATCH = 2000;
/** Pages of a folder's catalog read for capture dates. */
const DATE_PAGES = 10;

export function byPath(results: readonly RenameResult[]): ReadonlyMap<string, RenameResult> {
	return new Map(results.map((result) => [result.path, result]));
}

export function foldersOf(items: readonly { path: string }[]): string[] {
	return [...new Set(items.map((item) => parentFolder(item.path)))];
}

/** Each file's contents, a batch at a time; `found` sees every batch as it arrives. */
export async function readContentTypes(
	items: readonly FileInfo[],
	signal: AbortSignal,
	found: (contents: ReadonlyMap<string, ContentType>) => void
): Promise<void> {
	const files = items.filter((item) => !item.isDir).map((item) => item.path);
	const contents = new Map<string, ContentType>();
	for (let at = 0; at < files.length; at += CONTENT_BATCH) {
		for (const check of await contentTypes(files.slice(at, at + CONTENT_BATCH), signal))
			contents.set(check.path, check);
		if (!signal.aborted) found(new Map(contents));
	}
}

/**
 * Capture dates for items a folder listing gave without them. Library items carry their own;
 * a folder's catalog is read by name, a few pages at most.
 */
export async function readCatalogDates(
	items: readonly FileInfo[],
	signal: AbortSignal
): Promise<ReadonlyMap<string, CatalogDates>> {
	const wanted = new Set(items.filter((item) => !isCatalogItem(item)).map((item) => item.path));
	const found = new Map<string, CatalogDates>();
	for (const folder of foldersOf([...wanted].map((path) => ({ path })))) {
		let cursor: string | undefined;
		for (let page = 0; page < DATE_PAGES; page++) {
			const result = await queryLibrary(
				{ scope: [folder], sort: 'name', order: 'asc' },
				cursor,
				500,
				signal
			);
			for (const item of result.items)
				if (wanted.has(item.path))
					found.set(item.path, {
						date: item.date,
						...(item.takenAt ? { takenAt: item.takenAt } : {})
					});
			cursor = result.next;
			const done = [...wanted].every((path) => parentFolder(path) !== folder || found.has(path));
			if (!cursor || done) break;
		}
	}
	return found;
}

/** A conflict blocks the whole batch, so the preview checks all proposed names together. */
export async function dryRun(
	request: readonly { path: string; name: string }[],
	signal: AbortSignal
): Promise<ReadonlyMap<string, RenameResult>> {
	if (!request.length) return NO_RESULTS;
	return byPath((await renameMany(request, true, signal)).items);
}
