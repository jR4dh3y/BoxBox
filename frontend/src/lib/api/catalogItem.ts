/**
 * A file as search, the gallery, smart folders and collections return it: its entry plus what
 * the catalog read from it. Only lazy modules import this, so it stays out of the first download.
 */
import { parseFile, type FileInfo } from './files';
import { optionalString, record, string } from './parse';
import type { PathReference } from './remotePaths';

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

export function parseCatalogItem(
	value: unknown,
	source: PathReference = LOCAL_SOURCE
): CatalogItem {
	const item = record(value, 'item');
	const parsed: CatalogItem = {
		...parseFile(item, source),
		kind: oneOf(ITEM_KINDS, item.kind, 'item kind'),
		date: string(item.date, 'item date')
	};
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

/** Whether a listed item carries what the catalog read, as search and library items do. */
export function isCatalogItem(item: FileInfo): item is CatalogItem {
	return 'kind' in item && 'date' in item;
}
