import { onDestroy } from 'svelte';
import { SvelteSet } from 'svelte/reactivity';
import { isNativePath } from '#lib/api/desktop.js';
import type { FileInfo } from '#lib/api/files.js';
import { clipboardStore } from '#lib/stores/clipboard.svelte.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { toastStore } from '#lib/stores/toast.svelte.js';
import type { BrowseActions } from './actions.svelte';
import type { BrowseData } from './data.svelte';
import type { BrowseLocation } from './location.svelte';
import type { useBrowsePaste } from './paste.svelte';
import { browseRequests } from './requests.svelte';
import type { BrowseSelection } from './selection.svelte';
import type { TransferOperation, TransferSource } from './transfers';
import { opensAsFolder } from './links';

/** Keep folder navigation and row decoration available before the first file command. */
export function useFileActions(
	location: BrowseLocation,
	data: BrowseData,
	selection: BrowseSelection
) {
	let pasteController: ReturnType<typeof useBrowsePaste> | null = null;
	let pasteLoading: Promise<ReturnType<typeof useBrowsePaste>> | undefined;
	const loadPaste = () =>
		pasteController
			? Promise.resolve(pasteController)
			: (pasteLoading ??= import('./paste.svelte.js').then(
					({ useBrowsePaste: create }) => (pasteController = create(location, data))
				));
	const paste: ReturnType<typeof useBrowsePaste> = {
		get busy() {
			return pasteController?.busy ?? false;
		},
		async paste(...args) {
			return (await loadPaste()).paste(...args);
		},
		async transfer(operation: TransferOperation, items: TransferSource[], destination: string) {
			return (await loadPaste()).transfer(operation, items, destination);
		}
	};
	let controller = $state.raw<BrowseActions | null>(null);
	let loading: Promise<BrowseActions> | undefined;
	let active = true;
	onDestroy(() => (active = false));

	const favoritePaths = $derived(
		new SvelteSet(settingsStore.current.favoriteFolders.map((folder) => folder.path))
	);
	const cutPaths = $derived(
		new SvelteSet(
			clipboardStore.operation === 'cut' ? clipboardStore.items.map((item) => item.path) : []
		)
	);

	/** Resolves true once `command` has run; false when the page moved on before it could. */
	async function run(command: (actions: BrowseActions) => void | Promise<void>): Promise<boolean> {
		const path = location.path;
		const signal = browseRequests.sessionSignal;
		try {
			const actions =
				controller ??
				(await (loading ??= import('./actions.svelte.js').then(
					({ useBrowseActions }) =>
						(controller = useBrowseActions(location, data, selection, paste))
				)));
			if (!active || signal.aborted || location.path !== path) return false;
			await command(actions);
			return true;
		} catch (error) {
			if (active && !signal.aborted)
				toastStore.error(error instanceof Error ? error.message : 'Could not load file actions');
			return false;
		}
	}

	return {
		paste,
		run,
		get controller() {
			return controller;
		},
		get cutPaths() {
			return cutPaths;
		},
		get favoritePaths() {
			return favoritePaths;
		},
		get canPaste() {
			return clipboardStore.hasItems || (isNativePath(location.path) && data.canCreate);
		},
		openFile(file: FileInfo) {
			if (opensAsFolder(file)) location.navigate(file.path);
			else void run((actions) => actions.openFile(file));
		},
		handleContextMenuAction(action: string, items: FileInfo[]) {
			return run((actions) => actions.handleContextMenuAction(action, items));
		},
		/** Links named after the items, made in `destination`; the server numbers a taken name. */
		linkHere(items: readonly TransferSource[], destination: string) {
			return run((actions) => actions.createLinks(items, destination, (item) => item.name));
		}
	};
}
