/**
 * A file as search, the gallery, smart folders and collections return it: its entry plus what
 * the catalog read from it. Only lazy modules import this, so it stays out of the first download.
 */
import { parseFile, type FileInfo } from './files';
import { optionalString, record, string } from './parse';
import type { PathReference } from './remotePaths';
import { getExtension, getPreviewType } from '#lib/utils/fileTypes.js';

export const ITEM_KINDS = [
	'folder',
	'image',
	'video',
	'audio',
	'pdf',
	'document',
	'text',
	'archive',
	'other'
] as const;
export type ItemKind = (typeof ITEM_KINDS)[number];

export interface CatalogItem extends FileInfo {
	kind: ItemKind;
	/** What the gallery groups by: the capture time, else the modified time. Local, without a zone. */
	date: string;
	/** The capture time the file records, when it records one. */
	takenAt?: string;
	/** Pixels as shown, after rotation. */
	width?: number;
	height?: number;
	durationMs?: number;
	camera?: string;
}

/** The server's own items; library routes never answer for a paired server. */
export const LOCAL_SOURCE: PathReference = { kind: 'local', path: '' };

export function oneOf<T extends string>(options: readonly T[], value: unknown, label: string): T {
	const found = options.find((option) => option === value);
	if (found === undefined) throw new Error(`Invalid ${label}`);
	return found;
}

/** A count, size or id: a whole number from 0. */
export function whole(value: unknown, label: string): number {
	if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < 0)
		throw new Error(`Invalid ${label}`);
	return value;
}

export function optionalWhole(value: unknown, label: string): number | undefined {
	return value === undefined || value === null ? undefined : whole(value, label);
}

export function strings(value: unknown, label: string): string[] {
	if (!Array.isArray(value)) throw new Error(`Invalid ${label}`);
	return value.map((entry) => string(entry, label));
}

const ARCHIVE_EXTENSIONS = new Set(['zip', 'rar', '7z', 'tar', 'gz', 'bz2', 'xz', 'tgz', 'zst']);

function guessKind(name: string, isDir: boolean): ItemKind {
	if (isDir) return 'folder';
	const ext = getExtension(name);
	if (ARCHIVE_EXTENSIONS.has(ext)) return 'archive';
	switch (getPreviewType(name)) {
		case 'image':
			return 'image';
		case 'video':
			return 'video';
		case 'audio':
			return 'audio';
		case 'pdf':
			return 'pdf';
		case 'office':
			return 'document';
		case 'code':
		case 'text':
		case 'notebook':
			return 'text';
		default:
			return 'other';
	}
}

function parseCatalogFields(item: Record<string, unknown>, parsed: CatalogItem): CatalogItem {
	const takenAt = optionalString(item.takenAt, 'capture time');
	const width = optionalWhole(item.width, 'width');
	const height = optionalWhole(item.height, 'height');
	const durationMs = optionalWhole(item.durationMs, 'length');
	const camera = optionalString(item.camera, 'camera');
	if (takenAt) parsed.takenAt = takenAt;
	if (width) parsed.width = width;
	if (height) parsed.height = height;
	if (durationMs) parsed.durationMs = durationMs;
	if (camera) parsed.camera = camera;
	return parsed;
}

export function parseCatalogItem(
	value: unknown,
	source: PathReference = LOCAL_SOURCE
): CatalogItem {
	const item = record(value, 'item');
	return parseCatalogFields(item, {
		...parseFile(item, source),
		kind: oneOf(ITEM_KINDS, item.kind, 'item kind'),
		date: string(item.date, 'item date')
	});
}

/**
 * Parses a search result, accepting older servers that return plain `FileInfo`
 * without catalog fields and filling in name-based defaults.
 */
export function parseSearchCatalogItem(
	value: unknown,
	source: PathReference = LOCAL_SOURCE
): CatalogItem {
	const item = record(value, 'item');
	const file = parseFile(item, source);
	const kind =
		item.kind === undefined || item.kind === null
			? guessKind(file.name, file.isDir)
			: oneOf(ITEM_KINDS, item.kind, 'item kind');
	const date =
		item.date === undefined || item.date === null ? file.modTime : string(item.date, 'item date');
	return parseCatalogFields(item, { ...file, kind, date });
}

/** Whether a listed item carries what the catalog read, as search and library items do. */
export function isCatalogItem(item: FileInfo): item is CatalogItem {
	return 'kind' in item && 'date' in item;
}
