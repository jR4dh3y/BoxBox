/**
 * Shelf transfer execution: rechecks live existence/access, validates destination,
 * starts server copy/move jobs, removes succeeded items, and retains failures for retry.
 */

import { getFileInfo } from '#lib/api/files.js';
import { createJob } from '#lib/api/jobs.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';
import { shelfStore, type ShelfItem } from '#lib/stores/shelf.svelte.js';

export interface ShelfExecutionSummary {
	succeeded: number;
	failed: number;
	errors: string[];
}

function isDescendantOrSelf(source: string, destFolder: string): boolean {
	const s = source.replace(/^\/+|\/+$/g, '');
	const d = destFolder.replace(/^\/+|\/+$/g, '');
	return d === s || d.startsWith(`${s}/`);
}

export async function executeShelfTransfer(
	mode: 'copy' | 'move',
	destFolder: string,
	destReadOnly: boolean
): Promise<ShelfExecutionSummary> {
	if (shelfStore.busy || shelfStore.items.length === 0) {
		return { succeeded: 0, failed: 0, errors: [] };
	}
	if (!destFolder) {
		return {
			succeeded: 0,
			failed: shelfStore.items.length,
			errors: ['Open a destination folder before copying or moving shelved items.']
		};
	}
	if (destReadOnly) {
		const reason = 'Destination folder is read-only.';
		shelfStore.replaceItems(shelfStore.items.map((item) => ({ ...item, error: reason })));
		return { succeeded: 0, failed: shelfStore.items.length, errors: [reason] };
	}

	shelfStore.setBusy(true);
	let succeeded = 0;
	const retained: ShelfItem[] = [];
	const errors: string[] = [];

	try {
		for (const item of shelfStore.items) {
			if (item.isDir && isDescendantOrSelf(item.path, destFolder)) {
				const reason = `Cannot ${mode} "${item.name}" into itself or one of its subfolders.`;
				retained.push({ ...item, error: reason });
				errors.push(reason);
				continue;
			}
			if (mode === 'move' && item.sourceFolder === destFolder) {
				const reason = `"${item.name}" is already in this folder.`;
				retained.push({ ...item, error: reason });
				errors.push(reason);
				continue;
			}

			try {
				await getFileInfo(item.path);
			} catch (err) {
				const reason =
					err instanceof Error
						? err.message
						: `"${item.name}" is no longer available or accessible.`;
				retained.push({ ...item, error: reason });
				errors.push(reason);
				continue;
			}

			const destPath = `${destFolder}/${item.name}`;
			try {
				await createJob({
					type: mode,
					sourcePath: item.path,
					destPath,
					ask: true
				});
				succeeded += 1;
			} catch (err) {
				const reason = err instanceof Error ? err.message : `Failed to ${mode} "${item.name}".`;
				retained.push({ ...item, error: reason });
				errors.push(reason);
			}
		}

		shelfStore.replaceItems(retained);
		if (retained.length === 0) shelfStore.open = false;
		if (succeeded > 0) void browseRequests.changed(destFolder);
		return { succeeded, failed: retained.length, errors };
	} finally {
		shelfStore.setBusy(false);
	}
}
