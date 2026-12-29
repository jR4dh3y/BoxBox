import {
	ClipboardPaste,
	Copy,
	Download,
	Eye,
	FileArchive,
	FilePlus,
	FolderOpen,
	FolderPlus,
	Inbox,
	Info,
	Link,
	Pencil,
	Pin,
	PinOff,
	Scissors,
	Share2,
	Trash2
} from 'lucide-svelte';
import { isLocalDesktop, isNativePath, supportsServerTransfer } from '#lib/api/desktop.js';
import { listDirectory, type FileInfo, type MountPoint } from '#lib/api/files.js';
import { parseRemotePath, sameSource } from '#lib/api/remotePaths.js';
import type { FileContextAction } from '#lib/utils/fileContextMenu.js';
import { parentFolder } from '../details.js';
import { opensAsFolder } from '../links.js';
import { mountOf } from '../mounts.js';
import { unavailable, type Grant, type Permission } from './access.js';

const definitions = [
	['preview', 'Quick Look', Eye, 'Space'],
	['open-location', 'Show in folder', FolderOpen, 'Alt+Enter'],
	['copy', 'Copy', Copy, 'Ctrl+C'],
	['cut', 'Cut', Scissors, 'Ctrl+X'],
	['paste', 'Paste', ClipboardPaste, 'Ctrl+V'],
	['rename', 'Rename', Pencil, 'F2'],
	['add-to-shelf', 'Add to shelf', Inbox],
	['compress', 'Compress to ZIP', FileArchive],
	['create-link', 'Create link', Link],
	['share', 'Share', Share2],
	['download', 'Download', Download],
	['properties', 'Properties', Info, 'Alt+Enter'],
	['pin', 'Pin to Favorites', Pin],
	['unpin', 'Unpin from Favorites', PinOff],
	['delete', 'Move to Trash', Trash2, 'Del'],
	['new-folder', 'New folder', FolderPlus, 'Ctrl+Shift+N'],
	['new-file', 'New file', FilePlus]
] as const satisfies readonly (readonly [FileContextAction, string, typeof Copy, string?])[];

export type CommandId = (typeof definitions)[number][0];
export interface CommandContext {
	path: string;
	roots: readonly MountPoint[];
	readOnly: boolean;
	selected: FileInfo[];
	favorites: ReadonlySet<string>;
	clipboard: { items: FileInfo[]; operation: 'copy' | 'cut' | null };
	access: readonly Grant[];
}

const permissions: Partial<Record<CommandId, Permission>> = {
	cut: 'edit',
	delete: 'delete',
	rename: 'edit',
	share: 'manage',
	download: 'download',
	compress: 'download',
	copy: 'download',
	paste: 'download'
};

export function forFolder(id: CommandId) {
	return id === 'paste' || id === 'new-folder' || id === 'new-file';
}

export function targets(id: CommandId, context: CommandContext) {
	return id === 'paste' ? context.clipboard.items : forFolder(id) ? [] : context.selected;
}

function sameItem(item: FileInfo | undefined, prior: FileInfo): boolean {
	return (
		item !== undefined &&
		item.isDir === prior.isDir &&
		item.link?.isDir === prior.link?.isDir &&
		item.size === prior.size &&
		item.modTime === prior.modTime
	);
}

export function sameItems(items: FileInfo[], reviewed: FileInfo[]): boolean {
	if (items.length !== reviewed.length) return false;
	const original = new Map(reviewed.map((item) => [item.path, item]));
	return items.every((item) => sameItem(original.get(item.path), item));
}

/** Re-read each source folder once. A listing describes a link itself, even when it points to a folder. */
export async function sourcesUnchanged(items: FileInfo[], signal: AbortSignal): Promise<boolean> {
	const folders = new Map<string, FileInfo[]>();
	for (const item of items) {
		const folder = parentFolder(item.path);
		const group = folders.get(folder);
		if (group) group.push(item);
		else folders.set(folder, [item]);
	}
	for (const [folder, expected] of folders) {
		const listing = await listDirectory(folder, signal);
		const actual = new Map(listing.items.map((item) => [item.path, item]));
		if (!expected.every((item) => sameItem(actual.get(item.path), item))) return false;
	}
	return true;
}

export function blocked(id: CommandId, context: CommandContext): string | null {
	const { access, roots, path, readOnly } = context;
	const items = targets(id, context);
	const only = items[0];
	if (forFolder(id) || id === 'compress' || id === 'create-link') {
		if (!path) return 'Open a folder first.';
		if (id === 'paste' && !items.length) return 'Copy or cut items first.';
		if (readOnly) return 'This location is read-only.';
		const reason = unavailable(access, path, id === 'new-file' ? 'upload' : 'edit', roots);
		if (reason || (!items.length && forFolder(id))) return reason;
	}
	if (items.length === 0) return 'Select a file or folder first.';
	if (
		['preview', 'rename', 'share', 'open-location', 'pin', 'unpin'].includes(id) &&
		items.length !== 1
	)
		return 'Select just one item.';
	if (id === 'preview' && opensAsFolder(only)) return 'Select a file to preview.';
	if ((id === 'pin' || id === 'unpin') && !only.isDir) return 'Select a folder.';
	if (id === 'open-location') {
		const reason = unavailable(access, parentFolder(only.path), 'view', roots);
		if (reason) return 'You don’t have access to the containing folder.';
	}
	if (
		['add-to-shelf', 'compress', 'share', 'create-link', 'download'].includes(id) &&
		!supportsServerTransfer(items)
	)
		return 'Choose items on a BoxBox server.';
	if (id === 'download' && items.length > 1 && items.some((file) => file.isDir))
		return 'Download one folder at a time.';
	const moving = id === 'paste' && context.clipboard.operation === 'cut';
	const permission = moving ? 'edit' : (permissions[id] ?? 'view');
	if (readOnly && ['cut', 'rename', 'delete'].includes(id))
		return path ? 'This location is read-only.' : 'Open the containing folder first.';
	for (const item of items) {
		const reason = unavailable(access, item.path, permission, roots);
		if (reason) return reason;
		if (id === 'cut' || moving) {
			const remove = unavailable(access, item.path, 'delete', roots);
			if (remove) return remove;
		}
		if (moving && !sameSource(parseRemotePath(item.path), parseRemotePath(path)))
			return 'Moving between servers is unavailable. Copy the items instead.';
		if (id === 'create-link' && mountOf(roots, path) !== mountOf(roots, item.path))
			return 'Links must stay on the same drive.';
	}
	return null;
}

export function commands(context: CommandContext) {
	const pinned = context.selected.length === 1 && context.favorites.has(context.selected[0].path);
	const permanent = isLocalDesktop() && context.selected.some((item) => !isNativePath(item.path));
	return definitions
		.filter(([id]) => id !== (pinned ? 'pin' : 'unpin'))
		.map(([id, label, icon, shortcut]) => ({
			id,
			icon,
			shortcut,
			label: id === 'delete' && permanent ? 'Delete permanently' : label,
			reason: blocked(id, context)
		}));
}

export function previewFor(id: CommandId, context: CommandContext): string | null {
	const { path, clipboard } = context;
	switch (id) {
		case 'delete':
			return isLocalDesktop() && context.selected.some((item) => !isNativePath(item.path))
				? 'This can’t be undone.'
				: null;
		case 'paste':
			return clipboard.operation === 'cut' ? `Move to ${path}` : `Copy to ${path}`;
		case 'compress':
		case 'create-link':
			return context.selected.some((item) => parentFolder(item.path) !== path)
				? `In ${path}`
				: null;
		default:
			return null;
	}
}

export function needsPreview(id: CommandId, context: CommandContext) {
	return (
		id === 'delete' ||
		id === 'paste' ||
		(context.selected.length > 1 &&
			['compress', 'create-link', 'copy', 'cut', 'add-to-shelf', 'download'].includes(id))
	);
}
