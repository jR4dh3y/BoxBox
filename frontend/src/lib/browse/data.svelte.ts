import type { RemoteCatalogSnapshot, RemoteCatalogState } from './catalog';
import { parseRemotePath } from '#lib/api/remotePaths.js';
import { browseRequests } from './requests.svelte';
import { untrack } from 'svelte';
import type { BrowseSelection } from './selection.svelte';
import type { FileInfo } from '#lib/api/files.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { sortFiles } from './sortFiles';
import { isHidden } from './hidden';
import { mountOf } from './mounts';
import type { BrowseLocation } from './location.svelte';

/**
 * What the browser shows for the current location: drives, a folder listing, search results or
 * Recent.
 * Call during component setup so request leases follow the component lifecycle.
 */
export function useBrowseData(
	location: BrowseLocation,
	selection: BrowseSelection,
	catalog: () => RemoteCatalogSnapshot | undefined = () => undefined
) {
	const settings = $derived(settingsStore.current);
	const inRecent = $derived(location.place.kind === 'recent');
	const isSpecialPage = $derived(location.place.kind !== 'folder');
	const source = $derived(parseRemotePath(location.path));
	const isDeploymentRoot = $derived(source.kind === 'remote' && source.path === '');
	const deploymentState = $derived.by((): RemoteCatalogState | null => {
		if (source.kind !== 'remote') return null;
		const snapshot = catalog();
		if (!snapshot || snapshot.status.kind !== 'ready')
			return snapshot?.status ?? { kind: 'loading' };
		return (
			snapshot.states[source.serverId] ?? {
				kind: 'error',
				message: 'This deployment is no longer saved. Open Connections to add it again.'
			}
		);
	});
	const serverName = $derived(
		source.kind === 'remote'
			? catalog()?.servers.find((server) => server.id === source.serverId)?.name
			: undefined
	);
	const localCatalog = $derived(browseRequests.catalog());
	const folder = $derived(browseRequests.folder(location.path));
	const matches = $derived(browseRequests.matches(location.path, location.trimmedSearchQuery));
	/** The request behind the file list: Recent, the search or the folder. */
	const shown = $derived(
		inRecent ? localCatalog.recent : location.isSearchActive ? matches : folder
	);
	let acquiredRevision = $state(0);
	$effect(() => {
		const current = folder;
		if (!location.path || isDeploymentRoot) return;
		return untrack(() => {
			acquiredRevision = current.confirmed;
			return browseRequests.observe(location.path);
		});
	});
	$effect(() => {
		void localCatalog;
		const view = inRecent ? 'recent' : location.path === '' ? 'drives' : 'folder';
		return untrack(() => browseRequests.observeCatalog(view));
	});
	$effect(() => {
		void matches;
		const path = location.path;
		const query = location.trimmedSearchQuery;
		if (!path || isDeploymentRoot || !location.isSearchActive) return;
		return untrack(() => browseRequests.observeSearch(path, query));
	});

	const isAtRoot = $derived((location.path === '' && !isSpecialPage) || isDeploymentRoot);
	const combinedRoots = $derived([
		...(localCatalog.roots.value?.roots ?? []),
		...(catalog()?.roots ?? [])
	]);
	const roots = $derived(
		combinedRoots.filter(
			(root, index) => combinedRoots.findLastIndex((item) => item.name === root.name) === index
		)
	);
	const combinedDrives = $derived(
		isDeploymentRoot
			? (catalog()?.drives ?? []).filter((drive) => drive.name.startsWith(location.path + '/'))
			: [...(localCatalog.stats.value?.drives ?? []), ...(catalog()?.drives ?? [])]
	);
	const drives = $derived(
		combinedDrives.filter(
			(drive, index) => combinedDrives.findIndex((item) => item.name === drive.name) === index
		)
	);
	const directoryItems = $derived(folder.value?.items ?? []);
	const searchResults = $derived(matches.value?.results ?? []);

	const displayItems = $derived.by(() => {
		if (source.kind === 'remote' && shown.error) return [];
		const items: FileInfo[] = inRecent
			? (localCatalog.recent.value ?? [])
			: location.isSearchActive
				? searchResults
				: directoryItems;
		// Recent's were each opened by hand, hidden or not.
		const visible =
			settings.showHiddenFiles || inRecent ? items : items.filter((item) => !isHidden(item));
		const sort = location.listSort;
		return sort ? sortFiles(visible, sort.by, sort.dir) : visible;
	});

	let confirmed: { path: string; timestamp: number; items: readonly FileInfo[] } | undefined;
	$effect(() => {
		// Cached data and failed refreshes cannot establish that a selected file vanished.
		if (folder.pending || !folder.value || folder.error || folder.confirmed <= acquiredRevision)
			return;
		const timestamp = folder.confirmed;
		const items = directoryItems;
		const path = folder.value.path;
		untrack(() => {
			if (
				confirmed?.path === path &&
				confirmed.timestamp === timestamp &&
				confirmed.items === items
			)
				return;
			confirmed = { path, timestamp, items };
			if (!location.isSearchActive) selection.retain(items, path);
		});
	});

	$effect(() => {
		// Opening Recent reads it again, so a list that is not pending is one the server confirmed.
		const recent = localCatalog.recent;
		if (inRecent && !recent.pending && !recent.error && recent.value)
			selection.retain(recent.value);
	});

	const currentMount = $derived(location.path ? mountOf(roots, location.path) : undefined);
	// Special pages (Recent, Trash, Shared with me) are not writable folders: nothing is created, pasted or uploaded in them.
	const isReadOnly = $derived(
		isSpecialPage ||
			isDeploymentRoot ||
			(source.kind === 'remote' && !currentMount) ||
			(currentMount?.readOnly ?? false)
	);
	const fileListError = $derived(
		isAtRoot
			? (localCatalog.roots.error?.message ?? localCatalog.stats.error?.message ?? null)
			: (shown.error?.message ?? null)
	);

	return {
		get isDeploymentRoot() {
			return isDeploymentRoot;
		},
		get serverName() {
			return serverName;
		},
		get roots() {
			return roots;
		},
		get drives() {
			return drives;
		},
		get isAtRoot() {
			return isAtRoot;
		},
		get deploymentError() {
			return deploymentState?.kind === 'error' ? deploymentState.message : null;
		},
		get isLoadingDrives() {
			return isDeploymentRoot
				? deploymentState?.kind === 'loading'
				: (localCatalog.roots.pending && !localCatalog.roots.value) ||
						(localCatalog.stats.pending && !localCatalog.stats.value);
		},
		get isSearching() {
			return location.isSearchActive && matches.pending && !matches.value;
		},
		get isFileListLoading() {
			return shown.pending && !shown.value;
		},
		get fileListError() {
			return fileListError;
		},
		get displayItems() {
			return displayItems;
		},
		/** Changes each time the server confirms the listing shown. */
		get listingRevision() {
			return shown.confirmed;
		},
		/**
		 * Every name in the folder at `path`, hidden ones too, when that is the listing held;
		 * null otherwise, as for a search result's folder.
		 */
		namesIn(path: string): string[] | null {
			const listing = folder.value;
			return listing && listing.path === path ? listing.items.map((item) => item.name) : null;
		},
		get emptyListMessage() {
			if (inRecent) return 'No recent files';
			return location.isSearchActive
				? `No matches for "${location.trimmedSearchQuery}" in this folder`
				: 'This folder is empty';
		},
		get itemCount() {
			return isAtRoot ? drives.length : displayItems.length;
		},
		get isReadOnly() {
			return isReadOnly;
		},
		get canCreate() {
			return !isAtRoot && !isReadOnly;
		},
		get uploadDisabled() {
			return isAtRoot || isReadOnly;
		},

		/** Warms a folder the user is about to open without another cache owner. */
		prefetchDirectory(path: string) {
			void browseRequests.prefetch(path);
		},
		/** In Recent, path is '', and any change reads Recent again. */
		refresh() {
			void browseRequests.changed(location.path);
		},
		refreshAll() {
			void browseRequests.changed();
		},
		/** Settles when every load it started has finished, so Refresh can turn until then. */
		reload(): Promise<void> {
			return isAtRoot ? browseRequests.changed() : browseRequests.changed(location.path);
		},
		refetchDirectory() {
			void browseRequests.changed(location.path);
		}
	};
}

export type BrowseData = ReturnType<typeof useBrowseData>;
