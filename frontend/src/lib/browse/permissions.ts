import type { PermissionLock } from '#lib/api/properties.js';

/** Owner, group and others, each with its read, write and execute bit. */
export const PERMISSION_CLASSES = [
	{ id: 'owner', label: 'Owner', bits: [0o400, 0o200, 0o100] },
	{ id: 'group', label: 'Group', bits: [0o040, 0o020, 0o010] },
	{ id: 'others', label: 'Others', bits: [0o004, 0o002, 0o001] }
] as const;

export type PermissionClass = (typeof PERMISSION_CLASSES)[number];

export interface PermissionSegment {
	label: string;
	bit: number;
	on: boolean;
}

/** Read and Write, then Run (Open for a folder) only where execute means something. */
export function permissionSegments(
	mode: number,
	[read, write, run]: PermissionClass['bits'],
	isDir: boolean,
	runnable: boolean
): PermissionSegment[] {
	const segment = (label: string, bit: number) => ({ label, bit, on: (mode & bit) !== 0 });
	const segments = [segment('Read', read), segment('Write', write)];
	if (runnable) segments.push(segment(isDir ? 'Open' : 'Run', run));
	return segments;
}

export function toggleBit(mode: number, bit: number): number {
	return (mode ^ bit) & 0o777;
}

/** `drwxr-xr-x`: the kind, then the permission bits as `ls` shows them. */
export function modeString(mode: number, kind: 'd' | 'l' | '-'): string {
	let text: string = kind;
	for (let bit = 8; bit >= 0; bit--) text += mode & (1 << bit) ? 'rwx'.charAt((8 - bit) % 3) : '-';
	return text;
}

export function octalMode(mode: number): string {
	return mode.toString(8).padStart(3, '0');
}

export const LOCK_REASONS: Record<PermissionLock, string> = {
	readOnly: 'This drive is read-only.',
	symlink: 'A link has no permissions of its own.',
	notOwner: 'Only the owner can change these.',
	notInGroup:
		"You are not in this folder's group, so changing its permissions would stop new files from inheriting the group.",
	unavailable: 'This server does not allow changing them.'
};
