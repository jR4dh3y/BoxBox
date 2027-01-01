import { isNativePath } from '#lib/api/desktop.js';
import { createDirectory, createFile, deleteFile, rename, type FileInfo } from '#lib/api/files.js';
import { setHidden } from '#lib/api/hidden.js';
import { createChmodJob, createDeleteJob } from '#lib/api/jobs.js';
import { jobsStore } from '#lib/stores/jobs.svelte.js';

/** One request per item; the server edits each one's folder's .hidden in turn. */
export async function setItemsHidden(
	items: readonly FileInfo[],
	hidden: boolean,
	signal: AbortSignal
): Promise<void> {
	for (const item of items) {
		signal.throwIfAborted();
		await setHidden(item.path, hidden, signal);
	}
}

export function createItem(
	type: 'file' | 'directory',
	folder: string,
	name: string,
	signal: AbortSignal
) {
	return type === 'file'
		? createFile(folder, name, '', signal)
		: createDirectory(folder, name, signal);
}

export async function renameItem(
	oldPath: string,
	newPath: string,
	signal: AbortSignal
): Promise<void> {
	await rename(oldPath, newPath, signal);
	if (isNativePath(oldPath)) {
		const { desktopUndo } = await import('./undo.svelte');
		if (!signal.aborted) desktopUndo.rememberRename(oldPath, newPath);
	}
}

/** Files go at once; server folders become background jobs. */
export async function deleteItems(items: readonly FileInfo[], signal: AbortSignal): Promise<void> {
	const trashed: string[] = [];
	for (const item of items) {
		signal.throwIfAborted();
		if (isNativePath(item.path)) {
			const { trashDesktopFile } = await import('#lib/api/desktopTrash.js');
			trashed.push((await trashDesktopFile(item.path, signal)).id);
			const { desktopUndo } = await import('./undo.svelte');
			if (!signal.aborted) desktopUndo.rememberTrash([...trashed]);
		} else if (item.isDir) {
			const job = await createDeleteJob(item.path, signal);
			if (!signal.aborted) jobsStore.upsertJob(job);
		} else {
			await deleteFile(item.path, false, signal);
		}
	}
}

/** Moves server items to bounded Trash; returns counts plus items requiring permanent confirmation. */
export async function trashServerItems(
	items: readonly FileInfo[],
	signal: AbortSignal
): Promise<{ moved: number; failedItems: FileInfo[]; reasons: string[] }> {
	signal.throwIfAborted();
	const { moveToServerTrash } = await import('#lib/api/trash.js');
	signal.throwIfAborted();
	const res = await moveToServerTrash(
		items.map((item) => item.path),
		signal
	);
	const byPath: Record<string, FileInfo> = {};
	for (const item of items) byPath[item.path] = item;
	const failedItems: FileInfo[] = [];
	const reasons: string[] = [];
	for (const entry of res.recoveryUnavailable ?? []) {
		const found = byPath[entry.path];
		if (found) failedItems.push(found);
		reasons.push(entry.reason);
	}
	return { moved: res.items.length, failedItems, reasons };
}

/**
 * Starts the job that gives everything inside `folder` its permission bits `mode`. `session`
 * is the sign-in the click belongs to; once it ends the job is neither sent nor resent.
 */
export async function applyModeInside(
	folder: string,
	mode: number,
	session: AbortSignal
): Promise<void> {
	// Two jobs on one folder run side by side, so an older one could undo a newer choice.
	if (jobsStore.active.some((job) => job.type === 'chmod' && job.sourcePath === folder))
		throw new Error(
			'Permissions are still being applied inside this folder. Try again when that finishes.'
		);
	const job = await createChmodJob(folder, mode, session);
	if (!session.aborted) jobsStore.upsertJob(job);
}
