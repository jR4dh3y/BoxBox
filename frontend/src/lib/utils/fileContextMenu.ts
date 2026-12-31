/**
 * File Context Menu Configuration
 * Centralized definition of context menu items for file operations
 */

import { isNativePath, supportsServerTransfer } from '#lib/api/desktop.js';
import type { ContextMenuItem } from '#lib/components/ui/ContextMenu.svelte';
import type { FileInfo } from '#lib/api/files.js';
import { templateAction, type Template } from '#lib/browse/templates.js';
import { hiddenChange } from '#lib/browse/hiddenChange.js';
import type { Listing } from '#lib/browse/browsePlace.js';
import {
	CircleCheck,
	Copy,
	Eye,
	EyeOff,
	Scissors,
	ClipboardPaste,
	FilePlus,
	FolderPlus,
	Pencil,
	Trash2,
	Download,
	Info,
	Inbox,
	Pin,
	PinOff,
	Share2,
	Palette,
	FileArchive,
	Link,
	File as FileIcon,
	Folder,
	FolderOpen,
	LayoutTemplate,
	History,
	Layers,
	ListX,
	Plus
} from 'lucide-svelte';

export type FileContextAction =
	| 'select'
	| 'preview'
	| 'open-with'
	| 'open-terminal'
	| 'new-file'
	| 'new-folder'
	| 'copy'
	| 'cut'
	| 'paste'
	| 'add-to-shelf'
	| 'pin'
	| 'unpin'
	| 'rename'
	| 'hide'
	| 'unhide'
	| 'delete'
	| 'download'
	| 'share'
	| 'properties'
	| 'customize'
	| 'compress'
	| 'create-link'
	| 'open-location'
	| 'use-as-templates'
	| 'clear-recent'
	| 'add-to-collection'
	| 'add-to-new-collection'
	| 'remove-from-collection';

/** Adding to a collection names it in the action, as templates do. */
const COLLECTION_ACTION = 'add-to-collection:';

export function collectionAction(id: string): string {
	return COLLECTION_ACTION + id;
}

export function parseCollectionAction(action: string): string | null {
	return action.startsWith(COLLECTION_ACTION) ? action.slice(COLLECTION_ACTION.length) : null;
}

export interface FileContextMenuOptions {
	/** Selected items for the context menu */
	items: FileInfo[];
	/** Whether paste is available (clipboard has items) */
	canPaste: boolean;
	/** Paths currently pinned in the sidebar favorites section */
	favoritePaths?: Set<string>;
	/** Whether new files/folders can be created in the current location */
	canCreate?: boolean;
	/** Whether the current source refuses file mutations. */
	readOnly?: boolean;
	/** Whether creation actions should be included in this menu */
	includeCreateActions?: boolean;
	/** Starts touch selection with the items; a long press does the same, but is hard to find. */
	selectable?: boolean;
	/** The New from Template submenu's entries; it is left out when there are none. */
	templates?: readonly Template[];
	/** Where the items are listed; only in a folder is anything made. */
	listing?: Listing;
	/** The account's collections, for Add to collection; absent leaves it out. */
	collections?: readonly { id: string; name: string }[];
}

/** The New from Template submenu, or nothing when there are no templates. */
export function templateMenuItems(
	templates: readonly Template[],
	disabled: boolean
): ContextMenuItem[] {
	if (templates.length === 0) return [];
	return [
		{
			id: 'new-from-template',
			label: 'New from Template',
			icon: LayoutTemplate,
			disabled,
			submenu: templates.map((template) => ({
				id: templateAction(template),
				label: template.label,
				icon: template.isDir ? Folder : FileIcon
			}))
		}
	];
}

/**
 * Get context menu items for file operations
 * Configures disabled states based on selection
 */
export function getFileContextMenuItems(options: FileContextMenuOptions): ContextMenuItem[] {
	const {
		items,
		canPaste,
		favoritePaths = new Set<string>(),
		canCreate = false,
		readOnly = false,
		includeCreateActions = true,
		selectable = false,
		templates = [],
		listing = 'folder',
		collections
	} = options;
	const recent = listing === 'recent';
	const inFolder = listing === 'folder';
	const hasSelection = items.length > 0;
	const nativeSelection = hasSelection && items.every((item) => isNativePath(item.path));
	const hasMultiple = items.length > 1;
	const hasFolder = items.some((i) => i.isDir);
	const singleFile = items.length === 1 && !items[0].isDir;
	const singleItem = items.length === 1;
	const singleFolder = !hasMultiple && items[0]?.isDir ? items[0] : null;
	const isFavorite = singleFolder ? favoritePaths.has(singleFolder.path) : false;
	const hidden = hiddenChange(items);
	const createItems: ContextMenuItem[] =
		includeCreateActions && inFolder
			? [
					{ id: 'new-file', label: 'New File', icon: FilePlus, disabled: readOnly || !canCreate },
					{
						id: 'new-folder',
						label: 'New Folder',
						icon: FolderPlus,
						disabled: readOnly || !canCreate
					},
					...templateMenuItems(templates, readOnly || !canCreate),
					{ id: 'separator-create', label: '', separator: true }
				]
			: [];

	if (!hasSelection && recent)
		return [{ id: 'clear-recent', label: 'Clear Recent', icon: History }];
	// A library page is no folder: with nothing picked there is nothing to do.
	if (!hasSelection && !inFolder) return [];
	if (!hasSelection) {
		return [
			...createItems,
			{
				id: 'paste',
				label: 'Paste',
				icon: ClipboardPaste,
				shortcut: 'Ctrl+V',
				disabled: readOnly || !canPaste
			}
		];
	}

	return [
		...(selectable
			? [
					{ id: 'select', label: 'Select', icon: CircleCheck },
					{ id: 'separator-select', label: '', separator: true }
				]
			: []),
		...createItems,
		...(!inFolder && singleItem
			? [{ id: 'open-location', label: 'Show in folder', icon: FolderOpen }]
			: []),
		...(singleItem && isNativePath(items[0].path)
			? singleFolder
				? [{ id: 'open-terminal', label: 'Open in Terminal', icon: Info }]
				: [
						{ id: 'open-with', label: 'Open with…', icon: Info },
						{ id: 'preview', label: 'Preview', icon: Info }
					]
			: []),
		{ id: 'copy', label: 'Copy', icon: Copy, shortcut: 'Ctrl+C' },
		{ id: 'cut', label: 'Cut', icon: Scissors, shortcut: 'Ctrl+X', disabled: readOnly },
		...(supportsServerTransfer(items)
			? [{ id: 'add-to-shelf', label: 'Add to shelf', icon: Inbox }]
			: []),
		...(collections && supportsServerTransfer(items)
			? [
					{
						id: 'add-to-collection',
						label: 'Add to collection',
						icon: Layers,
						submenu: [
							...collections.map((collection) => ({
								id: collectionAction(collection.id),
								label: collection.name
							})),
							{ id: 'add-to-new-collection', label: 'New collection…', icon: Plus }
						]
					}
				]
			: []),
		...(listing === 'collection'
			? [{ id: 'remove-from-collection', label: 'Remove from collection', icon: ListX }]
			: []),
		{
			id: 'paste',
			label: 'Paste',
			icon: ClipboardPaste,
			shortcut: 'Ctrl+V',
			disabled: readOnly || !canPaste
		},
		...(singleFolder
			? [
					{
						id: isFavorite ? 'unpin' : 'pin',
						label: isFavorite ? 'Unpin from Favorites' : 'Pin to Favorites',
						icon: isFavorite ? PinOff : Pin
					},
					{ id: 'customize', label: 'Customize Folder…', icon: Palette },
					{ id: 'use-as-templates', label: 'Use as Templates Folder', icon: LayoutTemplate }
				]
			: []),
		// Both write into the current folder, on the items' server.
		...(supportsServerTransfer(items)
			? [
					{ id: 'separator-make', label: '', separator: true },
					{ id: 'compress', label: 'Compress to ZIP', icon: FileArchive, disabled: readOnly },
					{ id: 'create-link', label: 'Create Link', icon: Link, disabled: readOnly }
				]
			: []),
		{ id: 'separator-1', label: '', separator: true },
		// Several items open bulk rename; one is renamed where it is drawn.
		{
			id: 'rename',
			label: hasMultiple ? 'Rename…' : 'Rename',
			icon: Pencil,
			shortcut: 'F2',
			disabled: readOnly
		},
		// Unhide is greyed out for a dot name, which only a rename shows again.
		{
			id: hidden.kind,
			label: hidden.kind === 'hide' ? 'Hide' : 'Unhide',
			icon: hidden.kind === 'hide' ? EyeOff : Eye,
			disabled: readOnly || hidden.items.length === 0
		},
		{
			id: 'delete',
			label: nativeSelection ? 'Move to Trash' : 'Delete',
			icon: Trash2,
			shortcut: 'Del',
			disabled: readOnly
		},
		{ id: 'separator-2', label: '', separator: true },
		...(supportsServerTransfer(items)
			? [
					{
						id: 'download',
						label: singleFolder ? 'Download as ZIP' : 'Download',
						icon: Download,
						disabled: hasFolder && !singleFolder
					},
					{
						id: 'share',
						label: singleFile ? 'Share file…' : 'Share folder…',
						icon: Share2,
						disabled: !singleItem
					}
				]
			: []),
		{ id: 'properties', label: 'Properties', icon: Info, shortcut: 'Alt+Enter' }
	];
}
