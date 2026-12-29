<script lang="ts">
	/**
	 * Browse page - the file browser. The logic lives in `#lib/browse`; this page wires it to the UI.
	 */
	import { flushSync, onMount, untrack, type Snippet } from 'svelte';
	import { createDropZone } from '#lib/browse/dropZone.svelte.js';
	import type { DropQuestion } from '#lib/browse/fileDrop.js';
	import type { FileDropHandler } from '#lib/browse/fileDrag.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { isNativePath } from '#lib/api/desktop.js';
	import type { BrowsePanel } from './BrowseOverlays.svelte';
	import type { BrowsePaneState } from '#lib/browse/pane.svelte.js';
	import type { RemoteCatalogSnapshot } from '#lib/browse/catalog.js';
	import type { BrowseRuntime } from '#lib/browse/runtime.js';
	import Sidebar from '#lib/components/Sidebar.svelte';
	import Toolbar from '#lib/components/Toolbar.svelte';
	import FileList from '#lib/components/FileList.svelte';
	import StatusBar from '#lib/components/StatusBar.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import Notifications from '#lib/components/Notifications.svelte';
	import { shelfStore } from '#lib/stores/shelf.svelte.js';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { uploadQueue } from '#lib/stores/uploadQueue.svelte.js';
	import { jobsStore } from '#lib/stores/jobs.svelte.js';
	import { useFileActions } from '#lib/browse/fileActions.svelte.js';
	import { useBrowseData } from '#lib/browse/data.svelte.js';
	import { useBrowseLocation, type HistoryPlace } from '#lib/browse/location.svelte.js';
	import { type Place, type PlaceAction } from '#lib/browse/placeMenu.js';
	import { openInNewTab } from '#lib/browse/newTab.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { selectedFileBytes, useBrowseSelection } from '#lib/browse/selection.svelte.js';
	import { useBrowseUploads } from '#lib/browse/uploads.svelte.js';
	import { CONFIG } from '#lib/config.js';
	import { createHoverIntent } from '#lib/utils/hoverIntent.js';
	import type { AddAction } from '#lib/utils/addMenu.js';
	import { folderAppearance } from '#lib/browse/folderLooks.js';
	import { HoverCards } from '#lib/browse/hoverCards.svelte.js';
	import { rootLabel } from '#lib/browse/rootLabel.js';
	import { parentFolder } from '#lib/browse/details.js';
	import { getFileShortcut, isTextEntryTarget } from '#lib/browse/fileShortcuts.js';
	import { WheelZoom } from '#lib/browse/zoom.js';
	import { touchScreen } from '#lib/browse/touch.svelte.js';

	let {
		pane,
		catalog,
		onRuntime,
		onFocus,
		onToggleSidebar,
		focused = true
	}: {
		pane?: BrowsePaneState;
		catalog?: RemoteCatalogSnapshot;
		onRuntime?: (runtime: BrowseRuntime | null) => void;
		onFocus?: () => void;
		onToggleSidebar?: () => void;
		focused?: boolean;
	} = $props();
	const paneState = untrack(() => pane);
	const selection = paneState?.selection ?? useBrowseSelection();
	const location =
		paneState?.location ??
		useBrowseLocation({
			onLocationChange: () => selection.clear(),
			selection: () => selection.paths,
			onRestoreSelection: (paths) => selection.set(new Set(paths))
		});
	const data = useBrowseData(location, selection, () => catalog);
	onMount(() => {
		onRuntime?.({ location, data });
		return () => onRuntime?.(null);
	});
	const files = useFileActions(location, data, selection);
	const actions = $derived(files.controller);
	const uploads = useBrowseUploads(location, data);
	let dropQuestion = $state<DropQuestion | null>(null);
	let loadedDropHandler: FileDropHandler | null = null;
	let loadingDropHandler = false;
	function ensureDropHandler() {
		if (loadedDropHandler || loadingDropHandler) return;
		loadingDropHandler = true;
		void import('#lib/browse/fileDrop.js')
			.then(({ useFileDrop }) => {
				loadedDropHandler = useFileDrop(data, files.paste, (q) => (dropQuestion = q));
			})
			.finally(() => (loadingDropHandler = false));
	}
	const dropHandler: FileDropHandler = {
		over: (event, dest) =>
			loadedDropHandler ? loadedDropHandler.over(event, dest) : (ensureDropHandler(), false),
		drop: (event, dest) =>
			loadedDropHandler ? loadedDropHandler.drop(event, dest) : ensureDropHandler()
	};
	// A drag held on a folder, a crumb or a place opens it, so a drop can go deeper.
	const drop = createDropZone(
		() => dropHandler,
		(destination) => {
			if (destination !== location.path) location.navigate(destination);
		}
	);
	const settings = $derived(settingsStore.current);
	const inRecent = $derived(location.place.kind === 'recent');
	const inSharedWithMe = $derived(location.place.kind === 'shared-with-me');
	const inServerTrash = $derived(location.place.kind === 'trash');
	let panel = $state<BrowsePanel>(null);
	let sidebarOpen = $state(false);
	let toolbar: Toolbar | undefined;
	function handleAdd(action: AddAction) {
		if (action === 'upload-files') uploads.openPicker();
		else if (action === 'upload-folder') uploads.openFolderPicker();
		else if (action === 'paste') void files.paste.paste();
		else void files.handleContextMenuAction(action, []);
	}

	// Places are the special folders, such as Downloads, whose folders carry an emblem.
	const places = $derived(
		new Set(data.roots.filter((root) => root.kind === 'place').map((root) => root.name))
	);
	const appearance = (path: string) =>
		folderAppearance(path, places, settingsStore.current.folderLooks);
	const hover = new HoverCards({
		enabled: () => settingsStore.current.hoverDetails,
		location: (item) => (location.isSearchActive || inRecent ? parentFolder(item.path) : null),
		async listFolder(path) {
			await browseRequests.prefetch(path);
			const listing = browseRequests.folder(path).value;
			if (!listing) throw new Error('The folder could not be read');
			return listing.items;
		},
		async stats() {
			const { stats } = browseRequests.catalog();
			await stats.load();
			if (stats.error) throw stats.error;
			return stats.value?.drives ?? [];
		},
		roots: () => data.roots
	});
	// A press, scroll, key, drag or new folder covers or moves what the card describes.
	$effect(() => {
		void location.path;
		if (hasOpenDialog) hideHoverCard();
		return hideHoverCard;
	});
	const hideHoverCard = () => hover.hide();
	/** The item being renamed in place, and what its field reports back. */
	const renameEditor = $derived(
		actions?.renaming.kind === 'renaming'
			? {
					path: actions.renaming.file.path,
					isDir: actions.renaming.file.isDir,
					name: actions.renaming.name,
					problem: actions.renaming.problem,
					oninput: actions.setRenameName,
					oncommit: () => void actions?.confirmRename(),
					oncancel: actions.cancelRename
				}
			: null
	);

	const selectedBytes = $derived(selectedFileBytes(data.displayItems, selection.paths));
	$effect(() => {
		const path = location.path;
		if (!paneState || !path || !isNativePath(path)) return;
		let active = true;
		let stop: (() => void) | undefined;
		void import('#lib/browse/desktopWatch.js').then(({ watchDesktopDirectory }) => {
			if (active) stop = watchDesktopDirectory(path, () => data.reload());
		});
		return () => {
			active = false;
			stop?.();
		};
	});
	// Uploads keep running without their panel, so closing the error only hides the message.
	let uploadErrorDismissed = $state(false);

	function closeDialogs() {
		actions?.closeCreate();
		actions?.closeDelete();
		actions?.closeProperties();
	}
	// Overlays load on first use, so they stay out of the browse page's first download.
	const hasOpenDialog = $derived(
		actions?.createDialog.open || actions?.deleteDialog.open || actions?.propertiesItems != null
	);
	const onFolderHover = createHoverIntent(
		data.prefetchDirectory,
		CONFIG.query.prefetchHoverDelayMs
	);
	// A removed row never fires pointerleave, so drop a pending prefetch on navigation and teardown.
	$effect(() => {
		void location.path;
		return () => onFolderHover(null);
	});

	const listingProps = $derived({
		viewKey: location.viewKey,
		dropTarget: drop,
		items: data.displayItems,
		emptyMessage: data.emptyListMessage,
		selectedPaths: selection.paths,
		revealPath: location.isSearchActive || inRecent ? null : selection.revealPath,
		onRevealed: selection.revealed,
		isLoading: data.isFileListLoading,
		cutPaths: files.cutPaths,
		favoritePaths: files.favoritePaths,
		canPaste: files.canPaste,
		canCreate: data.canCreate,
		readOnly: data.isReadOnly,
		recent: inRecent,
		showFileExtensions: settings.showFileExtensions,
		previewOnSingleClick: settings.previewOnSingleClick,
		selectionCheckboxes: settings.selectionCheckboxes,
		fileIconTints: settings.fileIconTints,
		folderAppearance: appearance,
		hover: settings.hoverDetails && !hover.failed ? hover.files : undefined,
		renameEditor,
		onItemClick: files.openFile,
		onFolderHover,
		onSelectionChange: selection.set,
		onContextMenuAction: files.handleContextMenuAction
	});

	let initialQuery = $state('');
	let paletteRequested = false;
	function openPalette() {
		initialQuery = '';
		// Browsers can retain a failed import after the network returns.
		if (!paletteRequested && !navigator.onLine && !isLocalDesktop()) {
			panel = 'offline';
			return;
		}
		sidebarOpen = false;
		paletteRequested = true;
		panel = 'palette';
	}

	// Capture typing before the lazy dialog takes focus, including keys the grid would act on.
	function pendingPaletteKey(event: KeyboardEvent) {
		if (!focused || (panel !== 'palette' && panel !== 'offline')) return;
		if (
			document.activeElement?.closest('dialog') ||
			(event.key !== 'Escape' && document.activeElement?.closest('[role="alert"]'))
		)
			return;
		event.preventDefault();
		event.stopPropagation();
		if (event.key === 'Escape') panel = null;
		else if (
			panel === 'palette' &&
			!event.ctrlKey &&
			!event.metaKey &&
			!event.altKey &&
			!event.isComposing
		) {
			if (event.key === 'Backspace') initialQuery = initialQuery.slice(0, -1);
			else if (event.key.length === 1) initialQuery += event.key;
		}
	}
	// Presses of Refresh still loading; the icon turns while any is.
	let refreshes = $state(0);
	async function refreshAll() {
		refreshes++;
		try {
			await data.reload();
		} finally {
			refreshes--;
		}
	}
	function toggleDetails() {
		settingsStore.set({
			...settingsStore.current,
			detailsPanel: !settingsStore.current.detailsPanel
		});
	}
	const detailsVisible = $derived(settings.detailsPanel && !paneState);
	let detailsMounted = $state(untrack(() => settingsStore.current.detailsPanel && !paneState));
	let detailsSlot = $state<HTMLDivElement>();
	$effect(() => {
		if (detailsVisible) detailsMounted = true;
		else if (!detailsSlot?.offsetParent || matchMedia('(prefers-reduced-motion: reduce)').matches)
			detailsMounted = false;
	});
	/** A path as the path bar names it: the drive's label, then the folders under it. */
	function locationLabel(path: string): string {
		if (!path) return data.serverName ?? rootLabel();
		const [drive = '', ...rest] = path.split('/');
		const root = data.roots.find((candidate) => candidate.name === drive);
		return [root?.label ?? drive, ...rest].join('/');
	}
	const selectedItems = $derived(
		selection.count === 0 ? [] : data.displayItems.filter((item) => selection.paths.has(item.path))
	);
	/** Touch selection swaps the toolbar and status bar for its own two bars. */
	const touchSelecting = $derived(
		touchScreen.current && selectedItems.length > 0 && !data.isAtRoot && !paneState
	);
	let placeMenu = $state<{ x: number; y: number; place: Place } | null>(null);
	let renamingDrive = $state<string | null>(null);
	function openPlaceMenu(place: Place, x: number, y: number) {
		placeMenu = { x, y, place };
	}
	async function runPlaceAction(place: Place, action: PlaceAction) {
		switch (action) {
			case 'new-tab':
				openInNewTab(place.path);
				break;
			case 'paste':
				await files.paste.paste(place.path);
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
				renamingDrive = place.path;
				break;
			case 'unpin':
				settingsStore.unpinFavoriteFolder(place.path);
				break;
		}
	}
	function renameDrive(path: string, name: string | null) {
		renamingDrive = null;
		const current = settingsStore.current.driveNameOverrides[path];
		if (name === null) {
			if (current) void settingsStore.removeDriveName(path);
		} else if (
			name !== (current ?? '') &&
			name !== data.roots.find((root) => root.name === path)?.label &&
			name !== path
		) {
			void settingsStore.setDriveName(path, name);
		}
	}
	let historyMenu = $state<{ x: number; y: number; places: HistoryPlace[] } | null>(null);
	async function openHistoryMenu(back: boolean, x: number, y: number) {
		const places = await location.historyPlaces(back);
		historyMenu = places.length > 0 ? { x, y, places } : null;
	}
	/** A place's name in the history menu: the drive's label, or the folder's name. */
	function placeLabel(path: string): string {
		if (!path) return data.serverName ?? rootLabel();
		const root = data.roots.find((candidate) => candidate.name === path);
		return root?.label ?? path.split('/').at(-1) ?? path;
	}
	const activeView = $derived(data.isAtRoot ? location.driveViewMode : location.viewMode);
	const wheelZoom = new WheelZoom();
	/** Ctrl+wheel over the listing zooms it instead of the page. */
	function zoomWheel(node: HTMLElement) {
		const wheel = (event: WheelEvent) => {
			if (!(event.ctrlKey || event.metaKey)) return;
			event.preventDefault();
			const steps = wheelZoom.steps(event.deltaY, event.deltaMode);
			for (let step = 0; step < Math.abs(steps); step++)
				settingsStore.zoom(activeView, steps > 0 ? 'in' : 'out');
		};
		// Not passive, so the browser's own page zoom can be held back.
		node.addEventListener('wheel', wheel, { passive: false });
		return { destroy: () => node.removeEventListener('wheel', wheel) };
	}
	// The last pattern comes back, as the desktop app keeps it for the session.
	let lastPattern = $state('');

	function keydown(event: KeyboardEvent) {
		if (
			!focused ||
			event.defaultPrevented ||
			document.querySelector('[role="dialog"], dialog[open], [role="menu"]')
		)
			return;
		const shortcut = getFileShortcut(event);
		if (shortcut === null || (shortcut === 'search' && inRecent)) return;
		const editable = isTextEntryTarget(event.target);
		// Fields keep their own Ctrl+A, Ctrl+V and Escape; the location and search keys work anywhere.
		if (
			editable &&
			shortcut !== 'focus-location' &&
			shortcut !== 'palette' &&
			shortcut !== 'search' &&
			shortcut !== 'shortcuts'
		)
			return;
		const inFolder = !data.isAtRoot;
		// The location and search fields sit under the selection bar, so selecting ends first.
		if (touchSelecting && (shortcut === 'focus-location' || shortcut === 'search')) {
			selection.clear();
			flushSync();
		}
		switch (shortcut) {
			case 'palette':
				if (event.isComposing || renameEditor) return;
				openPalette();
				break;
			case 'focus-location':
				toolbar?.focusLocation();
				break;
			case 'search':
				if (!inFolder) return;
				toolbar?.focusSearch();
				break;
			case 'shortcuts':
				panel = 'shortcuts';
				break;
			case 'details':
				toggleDetails();
				break;
			case 'rename':
				if (selectedItems.length !== 1 || data.isReadOnly) return;
				void files.handleContextMenuAction('rename', selectedItems);
				break;
			case 'properties':
				if (selectedItems.length === 0) return;
				void files.handleContextMenuAction('properties', selectedItems);
				break;
			case 'paste':
				if (!data.canCreate) return;
				void files.paste.paste();
				break;
			case 'new-folder':
				if (!data.canCreate) return;
				void files.handleContextMenuAction('new-folder', []);
				break;
			case 'select-all':
				if (!inFolder) return;
				selection.set(new Set(data.displayItems.map((item) => item.path)));
				break;
			case 'clear-selection':
				if (selection.count === 0) return;
				selection.clear();
				break;
			case 'select-pattern':
				if (!inFolder) return;
				panel = 'pattern';
				break;
			case 'zoom-in':
			case 'zoom-out':
			case 'zoom-reset':
				settingsStore.zoom(
					activeView,
					shortcut === 'zoom-in' ? 'in' : shortcut === 'zoom-out' ? 'out' : 'reset'
				);
				break;
			case 'invert-selection':
				if (!inFolder) return;
				void import('#lib/browse/selectPattern.js').then(({ invertedPaths }) =>
					selection.set(invertedPaths(data.displayItems, selection.paths))
				);
				break;
			default:
				return;
		}
		event.preventDefault();
	}
</script>

{#snippet browserToolbar(
	extraActions?: Snippet,
	refresh: () => void = () => void refreshAll(),
	refreshDisabled = false,
	pageTitle: string | null = inRecent
		? 'Recent'
		: inSharedWithMe
			? 'Shared with me'
			: inServerTrash
				? 'Trash'
				: null
)}
	<Toolbar
		bind:this={toolbar}
		{pageTitle}
		pathSegments={location.segments}
		roots={data.roots}
		serverName={data.serverName}
		canGoBack={location.canGoBack}
		canGoForward={location.canGoForward}
		browserHistory={!paneState}
		onBack={location.back}
		onForward={location.forward}
		onHistoryMenu={(back, x, y) => void openHistoryMenu(back, x, y)}
		dropTarget={drop}
		onPlaceMenu={openPlaceMenu}
		onNavigate={location.navigate}
		onRefresh={refresh}
		onPalette={openPalette}
		{refreshDisabled}
		refreshing={refreshes > 0}
		actions={extraActions}
		onToggleDetails={paneState ? undefined : toggleDetails}
		detailsOpen={settings.detailsPanel}
		onSettings={() => {
			panel = 'general';
		}}
		onToggleSidebar={() => (onToggleSidebar ? onToggleSidebar() : (sidebarOpen = !sidebarOpen))}
		onAdd={handleAdd}
		canCreate={data.canCreate}
		canPaste={files.canPaste}
		uploadDisabled={data.uploadDisabled}
		showSearch={!data.isAtRoot && !pageTitle}
		searchValue={location.searchQuery}
		searchLoading={data.isSearching}
		onSearchInput={location.search}
		onSearchClear={location.clearSearch}
		includeHiddenSuggestions={settings.showHiddenFiles}
	/>
{/snippet}

{#snippet selectionBar(placement: 'top' | 'bottom')}
	{#await import('./SelectionBars.svelte') then { default: SelectionBars }}
		<SelectionBars
			{placement}
			selected={selectedItems}
			total={data.displayItems.length}
			canPaste={files.canPaste}
			canCreate={data.canCreate}
			readOnly={data.isReadOnly}
			recent={inRecent}
			favoritePaths={files.favoritePaths}
			onSelectAll={() => selection.set(new Set(data.displayItems.map((item) => item.path)))}
			onPalette={openPalette}
			onClear={selection.clear}
			onAction={(action, items) => files.handleContextMenuAction(action, items)}
		/>
	{:catch}
		<LoadError label="selection bar" inline />
	{/await}
{/snippet}

<svelte:window
	onkeydowncapture={pendingPaletteKey}
	ononline={() => {
		if (panel === 'offline') openPalette();
	}}
	onkeydown={(event) => {
		hideHoverCard();
		keydown(event);
	}}
	onpointerdowncapture={hideHoverCard}
	onwheelcapture={hideHoverCard}
	ondragstartcapture={hideHoverCard}
	ondragend={drop.release}
	ondrop={drop.release}
	oncontextmenucapture={hideHoverCard}
	onblur={hideHoverCard}
/>

<svelte:head>
	<title>BoxBox</title>
</svelte:head>

<div
	class="browse-shell flex h-full min-h-0 w-full overflow-hidden bg-surface-primary"
	onpointerdown={onFocus}
	onfocusin={onFocus}
	ondragenter={ensureDropHandler}
	ondragstart={ensureDropHandler}
	role="region"
	aria-label="File browser pane"
>
	<!-- Sidebar -->
	{#if !paneState}<Sidebar
			currentPath={location.path}
			recentActive={inRecent}
			onRecent={'openRecent' in location ? location.openRecent : undefined}
			sharedWithMeActive={inSharedWithMe}
			onSharedWithMe={!isLocalDesktop() && 'openSharedWithMe' in location
				? location.openSharedWithMe
				: undefined}
			trashActive={inServerTrash}
			onTrash={!isLocalDesktop() && 'openTrash' in location ? location.openTrash : undefined}
			roots={data.roots}
			onNavigate={location.navigate}
			{onFolderHover}
			onRowHover={hover.point}
			dropTarget={drop}
			onPlaceMenu={openPlaceMenu}
			{renamingDrive}
			onRenameDrive={renameDrive}
			open={sidebarOpen}
			onClose={() => (sidebarOpen = false)}
		/>{/if}

	<!-- Main content area -->
	<div class="flex min-h-0 min-w-0 flex-1 flex-col">
		<!-- Toolbar with navigation and path bar -->
		{#if paneState?.location.page !== 'trash'}
			<!-- The selection bar covers the toolbar instead of replacing it, so no row moves under the finger. -->
			<!-- The wrapper holds both on the toolbar's z-50 layer, so a later z-50 menu such as More draws over them. -->
			<div class="relative z-50">
				<!-- Covered, the toolbar keeps its height but leaves focus to the selection bar. -->
				<div class="contents" inert={touchSelecting}>{@render browserToolbar()}</div>
				{#if touchSelecting}
					<div class="absolute inset-0 z-[51]">{@render selectionBar('top')}</div>
				{/if}
			</div>
		{/if}

		<!-- The listing, and the Details panel beside it. -->
		<div class="flex min-h-0 flex-1">
			<!-- File list or Drive cards -->
			<div
				class="relative min-h-0 min-w-0 flex-1 overflow-hidden"
				ondragover={(event) => drop.over(event, location.path)}
				ondragleave={drop.leave}
				ondrop={(event) => drop.drop(event, location.path)}
				role="region"
				aria-label="File browser content"
				use:zoomWheel
			>
				<!-- Drag-drop overlay -->
				{#if drop.overPath === location.path && !data.isAtRoot}
					<div
						class="pointer-events-none absolute inset-0 z-20 flex items-center justify-center border-2 border-dashed border-accent bg-accent/10"
					>
						<div class="rounded-lg bg-surface-primary/90 px-6 py-4 shadow-lg backdrop-blur-sm">
							<span class="text-lg font-medium text-accent">Drop files to upload here</span>
						</div>
					</div>
				{/if}

				{#if paneState?.location.page === 'trash'}
					{#await import('./desktop/TrashPage.svelte') then { default: TrashPage }}<TrashPage
							onChanged={() => void browseRequests.changed()}
							toolbar={browserToolbar}
							selectionCheckboxes={settings.selectionCheckboxes}
						/>{/await}
				{:else if inSharedWithMe}
					{#await import('#lib/components/SharedWithMeView.svelte') then { default: SharedWithMeView }}
						<SharedWithMeView onOpenFolder={(path) => location.navigate(path)} />
					{:catch}
						<LoadError label="Shared with me" inline />
					{/await}
				{:else if inServerTrash}
					{#await import('#lib/components/ServerTrashView.svelte') then { default: ServerTrashView }}
						<ServerTrashView />
					{:catch}
						<LoadError label="Trash" inline />
					{/await}
				{:else if data.isDeploymentRoot && data.deploymentError}
					<div class="space-y-3 p-6 text-sm text-text-secondary">
						<p>
							{data.deploymentError}
						</p>
						<button
							type="button"
							class="app-button"
							data-variant="primary"
							data-size="md"
							onclick={() => {
								panel = 'connections';
							}}
						>
							Open Connections
						</button>
					</div>
				{:else if data.isAtRoot}
					<!-- The drives page loads alongside the drive list, so folder pages never download it. -->
					{#await import('#lib/components/Overview.svelte') then { default: Overview }}
						<Overview
							drives={data.drives}
							isLoading={data.isLoadingDrives}
							viewMode={location.driveViewMode}
							zoom={activeView === 'grid' ? settings.gridZoom : settings.listZoom}
							onOpen={(drive) => location.navigate(drive.name)}
							{onFolderHover}
						/>
					{:catch}
						<LoadError label="drives" inline />
					{/await}
				{:else if data.fileListError && data.displayItems.length === 0}
					<div role="alert" class="flex h-full items-center justify-center gap-3 p-6 text-sm">
						<span>{data.fileListError}</span>
						<button
							type="button"
							class="rounded border border-border-primary px-3 py-1 hover:bg-surface-secondary"
							onclick={data.reload}
						>
							Retry
						</button>
					</div>
				{:else if location.viewMode === 'grid'}
					{#await import('#lib/components/FileGrid.svelte') then { default: FileGrid }}
						<FileGrid
							{...listingProps}
							zoom={settings.gridZoom}
							folderPreviews={settings.folderPreviews}
						/>
					{:catch}
						<LoadError label="grid view" inline />
					{/await}
				{:else}
					<FileList
						{...listingProps}
						folderPath={location.path}
						listingRevision={data.listingRevision}
						sortBy={location.listSort?.by ?? null}
						sortDir={location.listSort?.dir}
						zoom={settings.listZoom}
						onSortChange={location.setSort}
					/>
				{/if}
			</div>
			<!-- It opens and closes by its width, so the columns make room as it moves. -->
			<div
				bind:this={detailsSlot}
				class="details-slot h-full shrink-0 overflow-hidden max-md:hidden"
				data-open={detailsVisible ? '' : undefined}
				inert={!detailsVisible}
				ontransitionend={(event) => {
					if (
						event.target === event.currentTarget &&
						event.propertyName === 'width' &&
						!detailsVisible
					) {
						detailsMounted = false;
					}
				}}
			>
				{#if detailsMounted}
					{#await import('#lib/components/DetailsPanel.svelte') then { default: DetailsPanel }}
						<DetailsPanel
							selected={selectedItems}
							folderCount={data.itemCount}
							folderName={inRecent
								? 'Recent'
								: (locationLabel(location.path).split('/').at(-1) ?? '')}
							{appearance}
							{locationLabel}
						/>
					{:catch}
						<LoadError label="Details" inline />
					{/await}
				{/if}
			</div>
		</div>

		<!-- Status bar -->
		{#if touchSelecting}
			{@render selectionBar('bottom')}
		{:else}
			<StatusBar
				itemCount={data.itemCount}
				selectedCount={selection.count}
				{selectedBytes}
				viewMode={activeView}
				onViewModeChange={location.setViewMode}
			/>
		{/if}
	</div>
</div>

{#if panel === 'offline'}
	<div
		role="alert"
		class="fixed top-4 left-1/2 z-[110] flex -translate-x-1/2 items-center gap-3 rounded-lg bg-surface-elevated px-4 py-3 text-sm shadow-lg"
	>
		Offline. Waiting to reconnect…
		<button
			class="app-button"
			data-variant="secondary"
			data-size="sm"
			onclick={() => (panel = null)}
		>
			Cancel
		</button>
	</div>
{:else if (actions?.previewFile && focused) || hasOpenDialog || actions?.permanentDeleteDialog.open || actions?.openWithFile || actions?.customizeFolder || actions?.shareItem || (focused && shelfStore.open) || dropQuestion || placeMenu || historyMenu || panel || hover.cards?.shown}
	{#await import('./BrowseOverlays.svelte') then { default: BrowseOverlays }}
		<BrowseOverlays
			{actions}
			{files}
			{appearance}
			{data}
			{focused}
			{hasOpenDialog}
			{closeDialogs}
			{hover}
			{location}
			{locationLabel}
			{places}
			{selection}
			{placeLabel}
			{dropQuestion}
			{placeMenu}
			{historyMenu}
			{sidebarOpen}
			{runPlaceAction}
			onCloseDrop={() => (dropQuestion = null)}
			onClosePlace={() => (placeMenu = null)}
			onCloseHistory={() => (historyMenu = null)}
			bind:panel
			{initialQuery}
			{selectedItems}
			{catalog}
			{lastPattern}
			rememberPattern={(pattern) => (lastPattern = pattern)}
		/>
	{:catch}
		<LoadError label="file browser controls" />
	{/await}
{/if}

<!-- Hidden file input for upload button -->
<input
	bind:this={uploads.fileInput}
	type="file"
	multiple
	class="hidden"
	onchange={uploads.handleInputChange}
/>
<input
	bind:this={uploads.folderInput}
	type="file"
	webkitdirectory
	class="hidden"
	onchange={uploads.handleInputChange}
/>

<!-- Toasts, a failed refresh and the upload panel stack in one column. -->
{#if focused}<Notifications>
		{#if jobsStore.jobs.size}{#await import('./desktop/TransferJobs.svelte') then { default: TransferJobs }}<TransferJobs
				/>{/await}{/if}
		{#if data.fileListError && data.displayItems.length > 0}
			<!-- The stale list stays visible, so the failure is a notice instead of a page error. -->
			<div
				role="alert"
				class="pointer-events-auto flex items-center gap-3 rounded-lg border border-border-primary bg-surface-secondary py-2 pr-2 pl-4 text-[13px] shadow-lg"
			>
				<span class="min-w-0 flex-1 text-text-primary">{data.fileListError}</span>
				<button
					type="button"
					class="app-button"
					data-variant="secondary"
					data-size="sm"
					onclick={data.reload}
				>
					Retry
				</button>
			</div>
		{/if}
		{#if uploadQueue.store?.hasUploads}
			{#await import('#lib/components/UploadPanel.svelte') then { default: UploadPanel }}
				<UploadPanel />
			{:catch}
				{#if !uploadErrorDismissed}
					<LoadError label="upload panel" onClose={() => (uploadErrorDismissed = true)} />
				{/if}
			{/await}
		{/if}
	</Notifications>{/if}
{#if focused && jobsStore.waiting.length}
	{#await import('./desktop/TransferQuestions.svelte') then { default: TransferQuestions }}
		<TransferQuestions />
	{/await}
{/if}

<style>
	.details-slot {
		width: 0;
		opacity: 0;
		transition:
			width 200ms cubic-bezier(0.2, 0, 0, 1),
			opacity 200ms cubic-bezier(0.2, 0, 0, 1);
	}
	.details-slot[data-open] {
		width: 260px;
		opacity: 1;
	}
	@media (prefers-reduced-motion: reduce) {
		.details-slot {
			transition: none;
		}
	}
</style>
