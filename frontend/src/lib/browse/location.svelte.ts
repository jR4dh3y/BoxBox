import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
import { resolve } from '$app/paths';
import { page } from '$app/state';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import type { SortDir, SortField, ViewMode } from '#lib/types/files.js';
import { parseBrowsePlace, type BrowsePlace } from './browsePlace.js';
import { folderExists } from './folderExists.js';
import { lastLocation, rememberLocation } from './startLocation.js';
import { onMount } from 'svelte';
import { folderView, isRootPath, type FolderSort } from './folderViews.js';
import { HistoryTrail } from './historyTrail.js';

export interface HistoryPlace {
	/** The history entry, for `travelTo`. */
	index: number;
	place: BrowsePlace;
}

/** Special pages are always there; a folder may be gone. */
const placeExists = (place: BrowsePlace) => place.kind !== 'folder' || folderExists(place.path);

function parseSortField(value: string | null): SortField | null {
	if (value === 'name' || value === 'size' || value === 'modTime' || value === 'type') return value;
	return null;
}

function parseSortDir(value: string | null): SortDir | null {
	return value === 'asc' || value === 'desc' ? value : null;
}

function parseViewMode(value: string | null): ViewMode | null {
	return value === 'list' || value === 'grid' ? value : null;
}

/**
 * Where the user is in the file browser. The URL holds it: `path` or `page=recent`, `q`, `sort`,
 * `dir` and `view`. A folder opened without `sort`, `dir` or `view` gets the ones remembered for it;
 * Recent keeps the order of use until a sort is picked, and remembers neither.
 * Call during component setup. `onLocationChange` runs when the folder changes, by link or by back/forward.
 */
export function useBrowseLocation(options: {
	onLocationChange: () => void;
	/** What is selected, remembered as the page leaves a history entry. */
	selection?: () => ReadonlySet<string>;
	/** Back and Forward put back what was selected in the entry they return to. */
	onRestoreSelection?: (paths: readonly string[]) => void;
}) {
	let historyMaxIndex = $state(page.state.browseHistoryIndex ?? 0);
	const trail = new HistoryTrail(typeof sessionStorage === 'undefined' ? null : sessionStorage);

	const place = $derived(parseBrowsePlace(page.url.searchParams));
	const path = $derived(place.kind === 'folder' ? place.path : '');
	const segments = $derived(path ? path.split('/') : []);
	const searchQuery = $derived(page.url.searchParams.get('q') ?? '');
	const trimmedSearchQuery = $derived(searchQuery.trim());
	const isSearchActive = $derived(trimmedSearchQuery.length >= 2);
	const opening = $derived.by(() => {
		const settings = settingsStore.current;
		const defaults = { by: settings.defaultSortBy, dir: settings.defaultSortDir };
		if (place.kind !== 'folder') return { mode: settings.defaultViewMode, sort: defaults };
		return folderView(settings.folderViews, path, {
			// The drive cards are the drives page's own look until a view is picked there.
			mode: isRootPath(path) ? 'grid' : settings.defaultViewMode,
			sort: defaults,
			perFolder: settings.viewPerFolder || isRootPath(path)
		});
	});
	const chosenSort = $derived(parseSortField(page.url.searchParams.get('sort')));
	const sortBy = $derived(chosenSort ?? opening.sort.by);
	const sortDir = $derived(parseSortDir(page.url.searchParams.get('dir')) ?? opening.sort.dir);
	const listSort = $derived<FolderSort | null>(
		// Search results keep the server's order, best first, until a sort is picked.
		(place.kind !== 'folder' || isSearchActive) && !chosenSort ? null : { by: sortBy, dir: sortDir }
	);
	const viewMode = $derived(parseViewMode(page.url.searchParams.get('view')) ?? opening.mode);
	const viewKey = $derived(
		JSON.stringify([
			place,
			isSearchActive ? trimmedSearchQuery : '',
			sortBy,
			sortDir,
			viewMode,
			settingsStore.current.showHiddenFiles
		])
	);
	const historyIndex = $derived(page.state.browseHistoryIndex ?? 0);
	const canGoBack = $derived(historyIndex > 0);
	const canGoForward = $derived(historyIndex < historyMaxIndex);

	// An app opened without a folder in its address starts where Settings say; a folder that
	// is gone leaves it on the drives.
	const startAt =
		page.url.searchParams.has('path') || place.kind === 'recent' ? null : lastLocation();
	onMount(() => {
		if (!startAt || settingsStore.current.startLocation !== 'last' || historyIndex !== 0) return;
		void folderExists(startAt).then((found) => {
			if (found && !page.url.searchParams.has('path') && place.kind === 'folder')
				updateParams({ path: startAt }, { replaceState: true });
		});
	});
	let arrivedAt = 0;
	/** The page is at a history entry; Recent is never where an app starts. */
	function arrive(index: number, fresh: boolean) {
		trail.arrive(index, place, fresh);
		arrivedAt = index;
		if (place.kind === 'folder') rememberLocation(path);
	}
	arrive(historyIndex, false);
	beforeNavigate((navigation) => {
		// Back, Forward and links leave the entry here; `navigate` already did for itself.
		if (navigation.type !== 'goto' && options.selection)
			trail.leave(historyIndex, options.selection());
	});
	afterNavigate((navigation) => {
		const index = historyIndex;
		arrive(index, navigation.type !== 'popstate' && index > arrivedAt);
		if (navigation.type !== 'popstate') return;
		options.onLocationChange();
		const selected = trail.at(index)?.selected ?? [];
		if (selected.length > 0) options.onRestoreSelection?.(selected);
	});

	/** Moves to the nearest place back or forward that still exists, as Thunar does. */
	async function travel(back: boolean): Promise<void> {
		const from = historyIndex;
		const next = back ? from - 1 : from + 1;
		if (next < 0 || next > historyMaxIndex) return;
		const places = trail.around(from, back, historyMaxIndex);
		// An entry from before the trail began is not known; the browser takes the step.
		if (places[0]?.index !== next) {
			history.go(back ? -1 : 1);
			return;
		}
		for (const place of places) {
			if (await placeExists(place.entry.place)) {
				if (historyIndex === from) history.go(place.index - from);
				return;
			}
		}
	}

	/** The places in a Back or Forward menu that still exist, nearest first. */
	async function historyPlaces(back: boolean): Promise<HistoryPlace[]> {
		const places = trail.around(historyIndex, back, historyMaxIndex);
		const found = await Promise.all(places.map(({ entry }) => placeExists(entry.place)));
		return places
			.filter((_, at) => found[at])
			.map(({ index, entry }) => ({ index, place: entry.place }));
	}

	/** Search, sort and view changes replace the history entry. A new folder adds one. */
	function updateParams(
		updates: Record<string, string | null>,
		{ replaceState = false }: { replaceState?: boolean } = {}
	) {
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- Only the navigation target string escapes this handler.
		const url = new URL(page.url.href);
		for (const [key, value] of Object.entries(updates)) {
			if (value) url.searchParams.set(key, value);
			else url.searchParams.delete(key);
		}
		const target = `${resolve('browse')}${url.search}${url.hash}`;

		if (replaceState) {
			void goto(target, {
				replace: true,
				reset: false,
				state: page.state
			});
			return;
		}

		const nextIndex = historyIndex + 1;
		historyMaxIndex = nextIndex;
		void goto(target, {
			reset: false,
			state: { ...page.state, browseHistoryIndex: nextIndex }
		});
	}

	/** The new place opens in its own view and sort, so the old place's are dropped. */
	function open(to: BrowsePlace) {
		// Remembered before the change clears it; Back brings it back.
		if (options.selection) trail.leave(historyIndex, options.selection());
		options.onLocationChange();
		updateParams({
			path: to.kind === 'folder' ? to.path : null,
			page: to.kind === 'folder' ? null : to.kind,
			id: 'id' in to ? to.id : null,
			q: null,
			sort: null,
			dir: null,
			view: null
		});
	}

	return {
		get place() {
			return place;
		},
		get path() {
			return path;
		},
		get segments() {
			return segments;
		},
		get searchQuery() {
			return searchQuery;
		},
		get trimmedSearchQuery() {
			return trimmedSearchQuery;
		},
		get isSearchActive() {
			return isSearchActive;
		},
		/** The order of the listing; null keeps the order the server gave. */
		get listSort() {
			return listSort;
		},
		get viewMode() {
			return viewMode;
		},
		get driveViewMode() {
			return viewMode;
		},
		get viewKey() {
			return viewKey;
		},
		get canGoBack() {
			return canGoBack;
		},
		get canGoForward() {
			return canGoForward;
		},
		navigate: (newPath: string) => open({ kind: 'folder', path: newPath }),
		/** Recent, Shared with me, Trash, the gallery, a collection or a smart folder. */
		openPlace: (to: Exclude<BrowsePlace, { kind: 'folder' }>) => open(to),
		back(): void {
			void travel(true);
		},
		forward(): void {
			void travel(false);
		},
		historyPlaces,
		/** Goes to a place a Back or Forward menu listed. */
		travelTo(index: number) {
			if (index !== historyIndex) history.go(index - historyIndex);
		},
		search: (query: string) => updateParams({ q: query.trim() || null }, { replaceState: true }),
		clearSearch: () => updateParams({ q: null }, { replaceState: true }),
		/**
		 * A folder keeps the sort picked in it; search results, the drives and Recent, whose path
		 * is '', are not a folder.
		 */
		setSort: (field: SortField, dir: SortDir) => {
			updateParams({ sort: field, dir }, { replaceState: true });
			if (!isRootPath(path) && !isSearchActive)
				settingsStore.chooseFolderSort(path, { by: field, dir });
		},
		setViewMode: (mode: ViewMode) => {
			updateParams({ view: mode }, { replaceState: true });
			if (place.kind === 'folder') settingsStore.chooseFolderMode(path, mode);
		}
	};
}

/** What every browser view's location offers; desktop panes have their own page navigation. */
export type BrowseLocation = Omit<ReturnType<typeof useBrowseLocation>, 'openPlace'>;
