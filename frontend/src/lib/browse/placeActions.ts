/** What a place's menu does, and naming a drive; both load with their first use. */
import type { MountPoint } from '#lib/api/files.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { openInNewTab } from './newTab.js';
import type { Place, PlaceAction } from './placeMenu.js';

export async function runPlaceAction(
	place: Place,
	action: PlaceAction,
	{
		paste,
		renameDrive
	}: { paste: (folder: string) => Promise<unknown>; renameDrive: (path: string) => void }
): Promise<void> {
	switch (action) {
		case 'new-tab':
			openInNewTab(place.path);
			break;
		case 'paste':
			await paste(place.path);
			break;
		case 'copy-path':
			try {
				const { copyText } = await import('#lib/utils/clipboard.js');
				await copyText(place.path);
			} catch {
				toastStore.error('The path could not be copied');
			}
			break;
		case 'rename-drive':
			renameDrive(place.path);
			break;
		case 'unpin':
			settingsStore.unpinFavoriteFolder(place.path);
			break;
	}
}

/** Keeps a drive's new name, or its own again for null; an unchanged name changes nothing. */
export function saveDriveName(
	path: string,
	name: string | null,
	roots: readonly MountPoint[]
): void {
	const current = settingsStore.current.driveNameOverrides[path];
	if (name === null) {
		if (current) void settingsStore.removeDriveName(path);
	} else if (
		name !== (current ?? '') &&
		name !== roots.find((root) => root.name === path)?.label &&
		name !== path
	) {
		void settingsStore.setDriveName(path, name);
	}
}
