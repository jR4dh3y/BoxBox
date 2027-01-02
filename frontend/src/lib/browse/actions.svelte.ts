import type { useBrowsePaste } from './paste.svelte';
import {
	isNativePath,
	isLocalDesktop,
	openDesktopFile,
	supportsServerTransfer
} from '#lib/api/desktop.js';
import {
	beginBrowseClipboardPublication,
	finishBrowseClipboardPublication,
	publishBrowseClipboardInOrder
} from './clipboardPublication';
import { SvelteSet } from 'svelte/reactivity';
import {
	createLink,
	getDirectoryArchiveUrl,
	getDownloadUrl,
	getFileInfo,
	type FileInfo
} from '#lib/api/files.js';
import { createCompressJob, type Job } from '#lib/api/jobs.js';
import { JobLostError, waitForJob } from '#lib/stores/waitForJob.js';
import { jobsStore } from '#lib/stores/jobs.svelte.js';
import { clipboardStore } from '#lib/stores/clipboard.svelte.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import { canPreview, getFileTypeDescription } from '#lib/utils/fileTypes.js';
import type { BrowseData } from './data.svelte';
import type { BrowseLocation } from './location.svelte';
import type { BrowseSelection } from './selection.svelte';
import { createNameProblem, nameProblem, unusedName } from './names.js';
import { browseRequests } from './requests.svelte';
import { rememberUse } from './recentUse';
import { parseTemplateAction } from './templates';
import { parentFolder } from './details';
import { hiddenChange, type HiddenChange } from './hiddenChange';
import type { LibraryQuery } from '#lib/api/library.js';

function errorMessage(error: unknown, fallback: string): string {
	return error instanceof Error ? error.message : fallback;
}

function download(items: FileInfo[]) {
	rememberUse(items.filter((item) => !item.isDir).map((item) => item.path));
	for (const item of items) {
		window.open(
			item.isDir ? getDirectoryArchiveUrl(item.path) : getDownloadUrl(item.path),
			'_blank'
		);
	}
}

/** An item being renamed where its name is drawn, with why the typed name cannot be used. */
export type Renaming =
	{ kind: 'idle' } | { kind: 'renaming'; file: FileInfo; name: string; problem: string | null };

export type NameDialog = ({ type: 'file' | 'directory' } | { type: 'rename'; file: FileInfo }) & {
	name: string;
	/** Why the typed name cannot be used, or null. */
	problem: string | null;
};

function parentOf(path: string): string {
	return path.substring(0, path.lastIndexOf('/'));
}

/** What the user does to files and folders: dialogs, file operations, clipboard and preview. */
export function useBrowseActions(
	location: BrowseLocation,
	data: BrowseData,
	selection: BrowseSelection,
	pasteController: ReturnType<typeof useBrowsePaste>
) {
	let openWithFile = $state<FileInfo | null>(null);
	let previewFile = $state<FileInfo | null>(null);
	let nameDialog = $state<NameDialog | null>(null);
	let renaming = $state.raw<Renaming>({ kind: 'idle' });

	/**
	 * The names already in `folder`, other than `except`'s. Empty when its listing is not held,
	 * as for a search result elsewhere; the server then refuses a name that is taken.
	 */
	function siblingNames(folder: string, except?: FileInfo): string[] {
		const names = data.namesIn(folder) ?? [];
		return except ? names.filter((name) => name !== except.name) : names;
	}
	let deleteDialog = $state<{ open: boolean; items: FileInfo[] }>({ open: false, items: [] });
	// Items that cannot enter bounded server Trash and require explicit permanent-delete confirmation.
	let permanentDeleteDialog = $state<{
		open: boolean;
		items: FileInfo[];
		reasons: string[];
	}>({ open: false, items: [], reasons: [] });
	// The items Properties describes; null when it is closed.
	let propertiesItems = $state.raw<FileInfo[] | null>(null);
	// The folder whose look is being chosen; null when Customize Folder is closed.
	let customizeFolder = $state<FileInfo | null>(null);
	// The file or folder being shared; null when the share dialog is closed.
	let shareItem = $state<FileInfo | null>(null);
	// Two or more items being renamed together; null when bulk rename is closed.
	let bulkRename = $state.raw<FileInfo[] | null>(null);
	// Items to add to a collection that is picked or made in a dialog.
	let collecting = $state.raw<{ items: FileInfo[]; mode: 'pick' | 'new' } | null>(null);
	// A search being saved as a smart folder.
	let savingSearch = $state.raw<{ name: string; query: LibraryQuery } | null>(null);

	function closeNameDialog() {
		nameDialog = null;
	}

	function renameTarget() {
		return !data.isReadOnly && selection.count === 1
			? data.displayItems.find((item) => selection.paths.has(item.path))
			: undefined;
	}
	function openNameDialog(type: NameDialog['type']) {
		if (type === 'rename') {
			const file = renameTarget();
			if (file) nameDialog = { type, file, name: file.name, problem: null };
			return;
		}

		if (!data.canCreate) {
			toastStore.error('Cannot create items in this location');
			return;
		}
		// A name not taken yet, as the desktop app suggests one.
		const taken = siblingNames(location.path);
		const name = unusedName(
			type === 'file' ? 'untitled.txt' : 'New folder',
			type === 'directory',
			(candidate) => taken.includes(candidate)
		);
		nameDialog = { type, name, problem: null };
	}

	async function confirmName() {
		if (!nameDialog || nameDialog.problem || data.isReadOnly) return;
		if (nameDialog.type === 'rename') {
			const { name, file } = nameDialog;
			closeNameDialog();
			await rename(file, name.trim());
			return;
		}
		if (!data.canCreate) return;
		if (!location.path) return;
		const name = nameDialog.name.trim();
		const problem = createNameProblem(name, siblingNames(location.path));
		if (problem) {
			nameDialog.problem = problem;
			return;
		}

		const { type } = nameDialog;
		const folder = location.path;
		const signal = browseRequests.sessionSignal;
		try {
			const { createItem } = await import('./mutations.js');
			const created = await createItem(type, folder, name, signal);
			if (signal.aborted) return;
			closeNameDialog();
			// The new item shows selected in the folder, so success needs no notice.
			selection.set(new SvelteSet([created.path]));
			data.refresh();
		} catch (error) {
			if (!signal.aborted) toastStore.error(errorMessage(error, 'Create failed'));
		}
	}

	function startRename(file: FileInfo) {
		renaming = { kind: 'renaming', file, name: file.name, problem: null };
	}

	/**
	 * Shows items just made in `folder` selected and, for one, edits its name in place, as the
	 * desktop app does after Compress. The field appears once the refreshed listing draws it.
	 */
	async function reveal(folder: string, created: readonly FileInfo[], rename: boolean) {
		const [only] = created.length === 1 ? created : [];
		if (rename && only && location.path === folder && renaming.kind === 'idle') {
			// Search results may leave the new item out, and the field is drawn in its row.
			if (location.isSearchActive) location.clearSearch();
			startRename(only);
		}
		await browseRequests.changed(folder);
		// Selected after the listing that holds them, which would otherwise prune them.
		if (location.path === folder) selection.set(new SvelteSet(created.map((file) => file.path)));
	}

	/** One link in `folder` per item; the server takes the first free name. */
	async function createLinks(
		items: readonly { path: string; name: string }[],
		folder: string,
		nameOf: (item: { name: string }) => string,
		rename = false
	) {
		const signal = browseRequests.sessionSignal;
		const created: FileInfo[] = [];
		try {
			for (const item of items) {
				signal.throwIfAborted();
				created.push(await createLink(folder, nameOf(item), item.path, signal));
			}
		} catch (error) {
			if (signal.aborted) return;
			toastStore.error(errorMessage(error, 'Could not create the link'));
		}
		if (!signal.aborted && created.length) await reveal(folder, created, rename);
	}

	/** Archives the items into the current folder as a job, then shows the archive for renaming. */
	async function compress(items: readonly FileInfo[]) {
		const folder = location.path;
		const signal = browseRequests.sessionSignal;
		let job: Job;
		try {
			job = await createCompressJob(
				items.map((item) => item.path),
				folder,
				signal
			);
		} catch (error) {
			if (!signal.aborted) toastStore.error(errorMessage(error, 'Compress failed'));
			return;
		}
		jobsStore.upsertJob(job);
		try {
			const done = await waitForJob(job.id, signal);
			// A failed or cancelled job explains itself in the transfer panel.
			if (done.state !== 'completed' || done.type !== 'compress' || signal.aborted) return;
			await reveal(folder, [await getFileInfo(done.destPath)], true);
		} catch (error) {
			if (signal.aborted) return;
			if (error instanceof JobLostError) {
				toastStore.error("The archive's job was lost, for example after a server restart");
				return;
			}
			// The archive exists; the finished job already refreshed the listing that shows it.
			toastStore.error(errorMessage(error, 'Could not select the archive'));
		}
	}

	/** Copies a template into this folder under a free name, then opens the copy for renaming. */
	async function createFromTemplate(template: { path: string; isDir: boolean }) {
		if (!data.canCreate) {
			toastStore.error('Cannot create items in this location');
			return;
		}
		const folder = location.path;
		const taken = siblingNames(folder);
		const signal = browseRequests.sessionSignal;
		try {
			const { copyTemplate } = await import('./fromTemplate.js');
			const created = await copyTemplate(template, folder, (name) => taken.includes(name), signal);
			const file = await getFileInfo(created);
			if (!signal.aborted) await reveal(folder, [file], true);
		} catch (error) {
			if (!signal.aborted)
				toastStore.error(errorMessage(error, 'The template could not be copied'));
		}
	}

	/** Hide or Unhide, then the folders that hold the items list them again. */
	async function changeHidden(change: HiddenChange) {
		const signal = browseRequests.sessionSignal;
		try {
			const { setItemsHidden } = await import('./mutations.js');
			await setItemsHidden(change.items, change.kind === 'hide', signal);
		} catch (error) {
			if (signal.aborted) return;
			const fallback = change.kind === 'hide' ? 'Could not hide it' : 'Could not unhide it';
			toastStore.error(errorMessage(error, fallback));
		}
		// Some may have changed before a failure.
		if (signal.aborted) return;
		const folders = [location.path, ...change.items.map((item) => parentFolder(item.path))];
		await Promise.all(
			folders
				.filter((folder, index) => folders.indexOf(folder) === index)
				.map((folder) => browseRequests.changed(folder))
		);
	}

	async function clearRecent() {
		// Only the sign-in that chose Clear may clear, even after a slow load or a token refresh.
		const signal = browseRequests.sessionSignal;
		try {
			const { clearRecentFiles } = await import('#lib/api/recent.js');
			await clearRecentFiles(signal);
			data.refresh();
		} catch (error) {
			if (!signal.aborted) toastStore.error(errorMessage(error, 'Recent could not be cleared'));
		}
	}

	async function publishClipboard(items: FileInfo[], operation: 'copy' | 'cut') {
		const revision = beginBrowseClipboardPublication();
		if (operation === 'copy') clipboardStore.copy(items);
		else clipboardStore.cut(items);
		if (!isLocalDesktop() || items.some((item) => !isNativePath(item.path))) {
			finishBrowseClipboardPublication(revision, 'failed');
			return;
		}
		try {
			const { setDesktopClipboard } = await import('#lib/api/desktopClipboard.js');
			await publishBrowseClipboardInOrder(() =>
				setDesktopClipboard(
					items.map((item) => item.path),
					operation
				)
			);
			finishBrowseClipboardPublication(revision, 'published');
		} catch {
			finishBrowseClipboardPublication(revision, 'failed');
		}
	}

	async function confirmRename() {
		const current = renaming;
		if (current.kind !== 'renaming') return;
		renaming = { kind: 'idle' };
		await rename(current.file, current.name.trim());
	}
	async function rename(file: FileInfo, newName: string) {
		// An unchanged name is not a rename.
		const oldPath = file.path;
		const parentPath = parentOf(oldPath);
		if (newName === file.name || nameProblem(newName, siblingNames(parentPath, file))) return;

		const newPath = parentPath ? `${parentPath}/${newName}` : newName;

		const signal = browseRequests.sessionSignal;
		try {
			const { renameItem } = await import('./mutations.js');
			await renameItem(oldPath, newPath, signal);
			if (signal.aborted) return;
			data.refetchDirectory();
		} catch (error) {
			if (signal.aborted) return;
			console.error('Rename failed:', error);
			toastStore.error(errorMessage(error, 'Rename failed'));
		}
	}

	/** Server items move to bounded Trash first; recovery-unavailable items require permanent confirmation. */
	async function deleteItems(
		items: FileInfo[],
		signal = browseRequests.sessionSignal,
		forcePermanent = false
	) {
		if (items.length === 0) return;

		const useServerTrash =
			!forcePermanent && !isLocalDesktop() && items.every((item) => !isNativePath(item.path));

		try {
			const mutations = await import('./mutations.js');
			if (useServerTrash) {
				const res = await mutations.trashServerItems(items, signal);
				if (signal.aborted) return;
				if (res.moved > 0) {
					toastStore.info(`Moved ${res.moved} item${res.moved === 1 ? '' : 's'} to Trash.`);
					selection.clear();
					data.refetchDirectory();
				}
				if (res.failedItems.length > 0) {
					permanentDeleteDialog = { open: true, items: res.failedItems, reasons: res.reasons };
				}
				return;
			}

			await mutations.deleteItems(items, signal);
			if (signal.aborted) return;
			selection.clear();
			data.refetchDirectory();
		} catch (error) {
			if (signal.aborted) return;
			console.error('Delete failed:', error);
			toastStore.error(errorMessage(error, 'Delete failed'));
		}
	}

	/** Adds the items to a collection, 1,000 at a time, and says how many were new to it. */
	async function addToCollection(id: string, items: readonly FileInfo[]) {
		const library = await import('#lib/library/collect.js');
		await library.addItems(id, items);
	}

	async function removeFromCollection(items: readonly FileInfo[]) {
		if (location.place.kind !== 'collection') return;
		const library = await import('#lib/library/collect.js');
		await library.removeItems(location.place.id, items);
	}

	async function confirmDelete() {
		const signal = browseRequests.sessionSignal;
		await deleteItems(deleteDialog.items, signal);
		if (!signal.aborted) deleteDialog = { open: false, items: [] };
	}

	async function confirmPermanentDelete() {
		const signal = browseRequests.sessionSignal;
		const items = permanentDeleteDialog.items;
		permanentDeleteDialog = { open: false, items: [], reasons: [] };
		await deleteItems(items, signal, true);
	}

	return {
		get openWithFile() {
			return openWithFile;
		},
		closeOpenWith() {
			openWithFile = null;
		},
		get previewFile() {
			return previewFile;
		},
		get nameDialog() {
			return nameDialog;
		},
		get renaming() {
			return renaming;
		},
		get deleteDialog() {
			return deleteDialog;
		},
		get permanentDeleteDialog() {
			return permanentDeleteDialog;
		},
		closePermanentDelete() {
			permanentDeleteDialog = { open: false, items: [], reasons: [] };
		},
		confirmPermanentDelete,
		get propertiesItems() {
			return propertiesItems;
		},
		get shareItem() {
			return shareItem;
		},
		get customizeFolder() {
			return customizeFolder;
		},
		get bulkRename() {
			return bulkRename;
		},
		closeBulkRename() {
			bulkRename = null;
		},
		get collecting() {
			return collecting;
		},
		get savingSearch() {
			return savingSearch;
		},
		/** Saves the words searched for in `folder` as a smart folder named after them. */
		saveSearch(folder: string, text: string) {
			if (text) savingSearch = { name: text, query: { text, scope: [folder] } };
		},
		closeSavingSearch() {
			savingSearch = null;
		},
		closeCollecting() {
			collecting = null;
		},
		closeCustomize() {
			customizeFolder = null;
		},
		setDialogName(name: string) {
			if (!nameDialog) return;
			nameDialog.name = name;
			nameDialog.problem =
				nameDialog.type === 'rename'
					? nameProblem(name.trim(), siblingNames(parentOf(nameDialog.file.path), nameDialog.file))
					: createNameProblem(name.trim(), siblingNames(location.path));
		},
		setRenameName(name: string) {
			if (renaming.kind !== 'renaming') return;
			renaming = {
				...renaming,
				name,
				problem: nameProblem(name.trim(), siblingNames(parentOf(renaming.file.path), renaming.file))
			};
		},
		closeNameDialog,
		createLinks,
		cancelRename() {
			renaming = { kind: 'idle' };
		},
		closeDelete() {
			deleteDialog = { open: false, items: [] };
		},
		closeProperties() {
			propertiesItems = null;
		},
		closeShare() {
			shareItem = null;
		},
		confirmName,
		openNameDialog,
		get canRenameSelection() {
			return !!renameTarget();
		},
		confirmRename,
		confirmDelete,
		/** The palette has already shown the exact items and asked for confirmation. */
		deleteAfterPreview(items: FileInfo[]) {
			if (!data.isReadOnly) return deleteItems(items);
		},

		openFile(file: FileInfo) {
			if (isNativePath(file.path)) {
				void openDesktopFile(file.path).catch((error) =>
					toastStore.error(errorMessage(error, 'Open failed'))
				);
				return;
			}
			if (!canPreview(file.name)) {
				toastStore.info(`Preview not available for ${getFileTypeDescription(file.name)}`);
				return;
			}
			previewFile = file;
			rememberUse([file.path]);
		},
		showPreview(file: FileInfo) {
			previewFile = file;
		},
		/** Quick Look's arrows and strip select the item alone, as in the folder behind it. */
		quickLookSelect(file: FileInfo) {
			selection.set(new SvelteSet([file.path]));
			previewFile = file;
		},
		quickLookOpenFolder(folder: FileInfo) {
			previewFile = null;
			location.navigate(folder.path);
		},
		closePreview() {
			previewFile = null;
		},
		fileSaved(file: FileInfo, session: AbortSignal) {
			rememberUse([file.path], session);
			if (previewFile?.path === file.path) previewFile = file;
			// Under Quick Look, Recent reads the saved file once the preview closes.
			data.refresh();
		},

		async handleContextMenuAction(action: string, items: FileInfo[]) {
			const template = parseTemplateAction(action);
			if (
				data.isReadOnly &&
				(template ||
					[
						'new-file',
						'new-folder',
						'cut',
						'paste',
						'rename',
						'hide',
						'unhide',
						'delete',
						'compress',
						'create-link'
					].includes(action))
			) {
				toastStore.error('This location is read-only or unavailable');
				return;
			}
			if (template) {
				await createFromTemplate(template);
				return;
			}
			const { parseCollectionAction } = await import('#lib/utils/fileContextMenu.js');
			const collection = parseCollectionAction(action);
			if (collection) {
				await addToCollection(collection, items);
				return;
			}
			const [only] = items.length === 1 ? items : [];
			switch (action) {
				case 'open-with':
					if (only && isNativePath(only.path)) openWithFile = only;
					break;
				case 'preview':
					if (only) {
						previewFile = only;
						rememberUse([only.path]);
					}
					break;
				case 'open-location':
					if (only) {
						const folder = parentFolder(only.path);
						// Reopening the same folder would replace its grid or list after the reveal.
						if (
							location.place.kind !== 'folder' ||
							location.path !== folder ||
							location.isSearchActive
						)
							location.navigate(folder);
						selection.reveal(only.path);
					}
					break;
				case 'use-as-templates':
					if (only?.isDir)
						settingsStore.set({ ...settingsStore.current, templatesFolder: only.path });
					break;
				case 'clear-recent':
					await clearRecent();
					break;
				case 'open-terminal':
					if (only?.isDir && isNativePath(only.path)) {
						const { openDesktopTerminal } = await import('#lib/api/desktopApps.js');
						try {
							await openDesktopTerminal(only.path);
						} catch (error) {
							toastStore.error(errorMessage(error, 'Terminal could not open'));
						}
					}
					break;
				case 'new-file':
					openNameDialog('file');
					break;
				case 'new-folder':
					openNameDialog('directory');
					break;
				case 'copy':
					await publishClipboard(items, 'copy');
					break;
				case 'cut':
					await publishClipboard(items, 'cut');
					break;
				case 'paste':
					await pasteController.paste();
					break;
				case 'pin':
					if (only?.isDir) {
						// The sidebar shows the pin; only failures notify, as in the desktop app.
						settingsStore.pinFavoriteFolder({ name: only.name, path: only.path });
					}
					break;
				case 'unpin':
					if (only?.isDir) {
						settingsStore.unpinFavoriteFolder(only.path);
					}
					break;
				case 'rename':
					if (only) startRename(only);
					else if (items.length > 1) bulkRename = items;
					break;
				// The palette's Add to collection picks the collection in a dialog.
				case 'add-to-collection':
				case 'add-to-new-collection':
					if (items.length > 0)
						collecting = { items, mode: action === 'add-to-collection' ? 'pick' : 'new' };
					break;
				case 'remove-from-collection':
					await removeFromCollection(items);
					break;
				case 'hide':
				case 'unhide': {
					const change = hiddenChange(items);
					if (change.kind === action && change.items.length > 0) await changeHidden(change);
					break;
				}
				case 'compress':
					// The job may run for minutes; the menu does not wait for it.
					if (supportsServerTransfer(items)) void compress(items);
					break;
				case 'create-link':
					if (supportsServerTransfer(items))
						await createLinks(items, location.path, (item) => `Link to ${item.name}`, true);
					break;
				case 'delete':
					if (settingsStore.current.confirmDelete) {
						deleteDialog = { open: true, items };
					} else {
						await deleteItems(items);
					}
					break;
				case 'download':
					if (supportsServerTransfer(items)) download(items);
					break;
				case 'share':
					if (only && supportsServerTransfer(items)) shareItem = only;
					break;
				case 'properties':
					if (items.length > 0) propertiesItems = items;
					break;
				case 'customize':
					if (only?.isDir) customizeFolder = only;
					break;
			}
		}
	};
}

export type BrowseActions = ReturnType<typeof useBrowseActions>;
