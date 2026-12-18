/**
 * The toolbar's "+" menu: everything that puts something new in the current folder.
 */

import type { ContextMenuItem } from '#lib/components/ui/ContextMenu.svelte';
import { ClipboardPaste, FilePlus, FolderPlus, FolderUp, Upload } from 'lucide-svelte';

export type AddAction = 'new-folder' | 'new-file' | 'paste' | 'upload-files' | 'upload-folder';

const ADD_ACTIONS: readonly AddAction[] = [
	'new-folder',
	'new-file',
	'paste',
	'upload-files',
	'upload-folder'
];

/** Paste is here too: a touch screen has no empty space to right-click for it. */
export function addMenuItems(
	canCreate: boolean,
	canUpload: boolean,
	canPaste: boolean
): ContextMenuItem[] {
	return [
		{ id: 'new-folder', label: 'New folder', icon: FolderPlus, disabled: !canCreate },
		{ id: 'new-file', label: 'New file', icon: FilePlus, disabled: !canCreate },
		{ id: 'paste', label: 'Paste', icon: ClipboardPaste, disabled: !canCreate || !canPaste },
		{ id: 'separator', label: '', separator: true },
		{ id: 'upload-files', label: 'Upload files', icon: Upload, disabled: !canUpload },
		{ id: 'upload-folder', label: 'Upload folder', icon: FolderUp, disabled: !canUpload }
	];
}

export function toAddAction(id: string): AddAction | undefined {
	return ADD_ACTIONS.find((action) => action === id);
}
