import { api, apiRequest } from './client';
import { array, boolean, isRecord, optionalString, record, string } from './parse';
import { number, parseRemotePath, pathEndpoint, qualifyPath, sourceEndpoint } from './remotePaths';

/** Why the server will not change an item's permissions. */
export type PermissionLock = 'readOnly' | 'symlink' | 'notOwner' | 'notInGroup' | 'unavailable';

/** An item's read, write and execute bits, 0 to 0o777, and whether they may change. */
export interface ItemPermissions {
	mode: number;
	/** Execute means something: a folder, or a file that is or looks like a program. */
	runnable: boolean;
	/** Null when the server may change them. */
	lock: PermissionLock | null;
}

/** Owner, group and dates, where the server's file system keeps them. */
export interface ItemProperties {
	path: string;
	owner: string | null;
	group: string | null;
	accessed: string | null;
	changed: string | null;
	/** Only for a single item, from servers that offer permission changes. */
	permissions: ItemPermissions | null;
}

export interface SelectionProperties {
	items: ItemProperties[];
	files: number;
	folders: number;
	bytes: number;
	/** False when the server stopped walking, so the totals are a lower bound. */
	complete: boolean;
}

/** Permission bits without set-id or sticky bits, which clients never send. */
export function permissionBits(value: unknown, label: string): number {
	const mode = number(value, label);
	if (!Number.isInteger(mode) || mode < 0 || mode > 0o777) throw new Error(`Invalid ${label}`);
	return mode;
}

const LOCKS: readonly PermissionLock[] = ['readOnly', 'symlink', 'notOwner', 'notInGroup'];

function parsePermissions(value: unknown): ItemPermissions | null {
	if (value === undefined || value === null) return null;
	const permissions = record(value, 'permissions');
	const locked = optionalString(permissions.locked, 'permission lock');
	return {
		mode: permissionBits(permissions.mode, 'mode'),
		runnable: boolean(permissions.runnable, 'runnable flag'),
		// A newer server may name a reason this client does not know yet.
		lock: boolean(permissions.editable, 'editable flag')
			? null
			: (LOCKS.find((lock) => lock === locked) ?? 'unavailable')
	};
}

function parseItem(value: unknown, qualify: (path: string) => string): ItemProperties {
	const item = record(value, 'item properties');
	return {
		path: qualify(string(item.path, 'item path')),
		owner: optionalString(item.owner, 'owner') ?? null,
		group: optionalString(item.group, 'group') ?? null,
		accessed: optionalString(item.accessed, 'accessed time') ?? null,
		changed: optionalString(item.changed, 'changed time') ?? null,
		permissions: parsePermissions(item.permissions)
	};
}

/** Properties of items on one source: the first item's server, or this one. */
export async function getProperties(
	paths: readonly string[],
	signal?: AbortSignal
): Promise<SelectionProperties> {
	const sources = paths.map(parseRemotePath);
	const source = sources[0];
	if (!source) throw new Error('Choose an item first');
	const value = await apiRequest<unknown>(sourceEndpoint(source, '/files'), {
		method: 'POST',
		body: { paths: sources.map((item) => item.path) },
		signal
	});
	if (!isRecord(value)) throw new Error('Invalid properties response');
	return {
		items: array(value.items, 'properties items').map((item) =>
			parseItem(item, (path) => qualifyPath(source, path))
		),
		files: number(value.files, 'file count'),
		folders: number(value.folders, 'folder count'),
		bytes: number(value.bytes, 'byte count'),
		complete: boolean(value.complete, 'complete flag')
	};
}

/**
 * Gives one item the permission bits `mode`, keeping its set-id and sticky bits, and returns
 * the bits it has afterwards.
 * PATCH /api/v1/files/*path with `{ mode }`
 */
export async function setMode(path: string, mode: number, signal?: AbortSignal): Promise<number> {
	const value = await api.patch<unknown>(pathEndpoint(path, '/files'), { mode }, signal);
	return permissionBits(record(value, 'mode response').mode, 'mode');
}
