<script lang="ts">
	/**
	 * Items from many folders, each with where it is: a search's results, a collection or a smart
	 * folder. Tabs pick a kind; photos and videos come first as tiles, the rest as lines with the
	 * passage that matched.
	 */
	import { onDestroy, untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { isCatalogItem, type CatalogItem } from '#lib/api/catalogItem.js';
	import type { FileInfo } from '#lib/api/files.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import { parentFolder } from '#lib/browse/details.js';
	import type { useFileActions } from '#lib/browse/fileActions.svelte.js';
	import type { BrowseLocation } from '#lib/browse/location.svelte.js';
	import type { RenameEditor } from '#lib/browse/renameEditor.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import type { BrowseSelection } from '#lib/browse/selection.svelte.js';
	import { holdItems, touchScreen } from '#lib/browse/touch.svelte.js';
	import { ViewCursor } from '#lib/browse/viewCursor.svelte.js';
	import { catalogLive } from '#lib/library/catalogLive.svelte.js';
	import { removePaths } from '#lib/library/collect.js';
	import { LIST_LIMIT, LibraryList, type ItemsSource } from '#lib/library/listPage.svelte.js';
	import { savedViews } from '#lib/library/saved.svelte.js';
	import {
		isMedia,
		matchesByPath,
		relativeFolder,
		searchTabs,
		tabItems,
		type SearchTab
	} from '#lib/search/results.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { CONFIG } from '#lib/config.js';
	import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import LoadError from '../LoadError.svelte';
	import PaneMessage from '../ui/PaneMessage.svelte';
	import ItemRow from './ItemRow.svelte';
	import MediaTile from './MediaTile.svelte';

	let {
		source,
		data,
		selection,
		files,
		location,
		renameEditor,
		onVisibleItems
	}: {
		source: ItemsSource;
		data: BrowseData;
		selection: BrowseSelection;
		files: ReturnType<typeof useFileActions>;
		location: BrowseLocation;
		renameEditor: RenameEditor | null;
		onVisibleItems?: (items: readonly CatalogItem[] | null) => void;
	} = $props();

	// A collection or smart folder loads its own items; a search's come with the folder's data.
	const start = untrack(() => source);
	const list = start.kind === 'search' ? null : new LibraryList(start);
	onDestroy(() => list?.dispose());
	if (list) {
		$effect(() => {
			void catalogLive.files;
			void savedViews.revision;
			untrack(() => void list.refresh());
		});
		$effect(() =>
			browseRequests.onChange((event) => (event === 'changed' ? list.refresh() : undefined))
		);
		$effect(() => {
			const state = list.state;
			const named =
				start.kind === 'collection'
					? savedViews.collection(start.id)?.name
					: start.kind === 'smart-folder'
						? savedViews.smartFolder(start.id)?.name
						: undefined;
			data.setPlaceView({
				title: state.kind === 'ready' ? state.title : (named ?? ''),
				items: state.kind === 'ready' ? state.items : [],
				count: state.kind === 'ready' ? state.items.length : 0,
				loading: state.kind === 'loading',
				error: state.kind === 'failed' ? state.message : null,
				empty:
					start.kind === 'collection'
						? 'This collection is empty'
						: 'Nothing matches this smart folder'
			});
		});
		$effect(() => () => data.setPlaceView(null));
		// A refreshed list drops picks of items it no longer holds.
		$effect(() => {
			const state = list.state;
			if (state.kind === 'ready' && !state.more) selection.retain(state.items);
		});
	}

	const searchRequest = $derived(
		source.kind === 'search'
			? browseRequests.matches(location.path, location.trimmedSearchQuery)
			: undefined
	);
	const response = $derived(searchRequest?.value);
	const matches = $derived(matchesByPath(response?.results ?? []));
	const items = $derived(data.displayItems.filter(isCatalogItem));
	const tabs = $derived(searchTabs(items.map((item) => item.kind)));
	let tab = $state<SearchTab>('all');
	// A new search, or a kind no longer found, goes back to All.
	$effect(() => {
		void location.trimmedSearchQuery;
		const shown = tabs;
		untrack(() => {
			if (!shown.some((entry) => entry.value === tab)) tab = 'all';
		});
	});
	let lastQuery = untrack(() => location.trimmedSearchQuery);
	$effect(() => {
		const query = location.trimmedSearchQuery;
		untrack(() => {
			if (query !== lastQuery) tab = 'all';
			lastQuery = query;
		});
	});

	const ordered = $derived(tabItems(tab, items));
	$effect(() => {
		const visible = ordered;
		onVisibleItems?.(visible);
		return () => onVisibleItems?.(null);
	});
	// Narrow selections when switching tabs so hidden items are never targeted,
	// without pruning while search or saved-view results are refreshing.
	function selectTab(next: SearchTab) {
		if (next === tab) return;
		tab = next;
		if (next !== 'all' && selection.paths.size > 0) selection.retain(tabItems(next, items));
	}
	// Drop vanished selections once a confirmed search answer arrives.
	$effect(() => {
		if (!searchRequest || searchRequest.pending || searchRequest.error || !searchRequest.value)
			return;
		void searchRequest.confirmed;
		const visible = ordered;
		untrack(() => {
			if (selection.paths.size > 0) selection.retain(visible);
		});
	});
	const media = $derived(ordered.filter((item) => isMedia(item.kind)));
	const rest = $derived(ordered.filter((item) => !isMedia(item.kind)));
	/** Photos and Videos are all tiles; elsewhere tiles come first, then lines. */
	const tiles = $derived(tab === 'photos' || tab === 'videos' ? ordered : media);
	const lines = $derived(tab === 'photos' || tab === 'videos' ? [] : rest);
	// A search's photos are one strip, as there are usually few among its results.
	const strip = $derived(source.kind === 'search' && tab === 'all');

	const query = $derived(source.kind === 'search' ? location.trimmedSearchQuery : '');
	const folderOf = (item: CatalogItem) =>
		source.kind === 'search' ? relativeFolder(item.path, location.path) : parentFolder(item.path);

	let view = $state<HTMLDivElement | null>(null);
	let width = $state(0);
	const TILE = 112;
	const columns = $derived(Math.max(1, Math.floor((width - 24 + 2) / (TILE + 2))));
	const cursor = new ViewCursor(() => ({
		items: ordered,
		selectedPaths: selection.paths,
		onSelectionChange: selection.set,
		onContextMenuAction: files.handleContextMenuAction
	}));
	$effect(() => cursor.follow(selection.paths));
	const touch = $derived(touchScreen.current);
	const shownActive = $derived(touch ? null : cursor.activePath);

	const loading = $derived(data.isFileListLoading);
	const spinner = createDelayedFlag(() => loading, CONFIG.ui.spinnerDelayMs);
	const settings = $derived(settingsStore.current);

	let menu = $state<{ x: number; y: number; items: FileInfo[]; selectable?: boolean } | null>(null);

	function click(item: CatalogItem, event: MouseEvent) {
		view?.focus({ preventScroll: true });
		if (touchScreen.finger) {
			if (cursor.tap(item) === 'open') files.openFile(item);
			return;
		}
		if (cursor.click(item, event) === 'replaced' && settings.previewOnSingleClick)
			files.openFile(item);
	}

	function open(item: CatalogItem) {
		if (touchScreen.finger || settings.previewOnSingleClick) return;
		files.openFile(item);
	}

	function openMenu(item: CatalogItem, event: MouseEvent) {
		event.preventDefault();
		view?.focus({ preventScroll: true });
		if (touchScreen.finger) {
			menu = {
				x: event.clientX,
				y: event.clientY,
				items: cursor.menuTargets(item),
				selectable: true
			};
			return;
		}
		cursor.point(item);
		const picked = ordered.filter(
			(entry) => selection.paths.has(entry.path) || entry.path === item.path
		);
		menu = { x: event.clientX, y: event.clientY, items: picked.length > 0 ? picked : [item] };
	}

	function reveal(path: string) {
		view
			?.querySelector(`[data-file-path="${CSS.escape(path)}"]`)
			?.scrollIntoView({ block: 'nearest' });
	}
	$effect(() => {
		if (selection.paths.size !== 1) return;
		const [path] = selection.paths;
		untrack(() => reveal(path));
	});

	function keydown(event: KeyboardEvent) {
		if (event.target instanceof Element && event.target.closest('[role="menu"], input')) return;
		if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
			const targets = cursor.targets();
			const bounds = view?.getBoundingClientRect();
			if (targets.length > 0 && bounds) {
				event.preventDefault();
				menu = { x: bounds.left + 40, y: bounds.top + 40, items: targets };
			}
			return;
		}
		const grid = tab === 'photos' || tab === 'videos';
		const moved = cursor.key(
			event,
			{ grid: true, columns: grid ? columns : 1, page: 10 },
			performance.now()
		);
		if (moved.kind !== 'ignored') {
			event.preventDefault();
			if (moved.kind === 'moved') reveal(ordered[moved.index]?.path ?? '');
			return;
		}
		const active = ordered[cursor.activeIndex];
		if (event.key === 'Enter' && !event.altKey && active) {
			event.preventDefault();
			files.openFile(active);
			return;
		}
		const command = event.ctrlKey || event.metaKey;
		const action =
			event.key === 'Delete'
				? 'delete'
				: event.key === 'F2'
					? 'rename'
					: command && (event.key === 'c' || event.key === 'C')
						? 'copy'
						: command && (event.key === 'x' || event.key === 'X')
							? 'cut'
							: null;
		const targets = cursor.targets();
		if (!action || targets.length === 0) return;
		event.preventDefault();
		void files.handleContextMenuAction(action, targets);
	}

	const missing = $derived(list?.state.kind === 'ready' ? list.state.missing : []);
	const missingNames = $derived(missing.map((path) => path.split('/').at(-1) ?? path));
	let removing = $state(false);
	async function removeMissing() {
		if (start.kind !== 'collection' || removing) return;
		removing = true;
		await removePaths(start.id, missing);
		removing = false;
	}
</script>

{#snippet tile(item: CatalogItem, size: number)}
	{@const selected = selection.paths.has(item.path)}
	{@const renaming = renameEditor?.path === item.path}
	<!-- svelte-ignore a11y_click_events_have_key_events -->
	<div
		class="relative shrink-0 cursor-default rounded-[2px] bg-surface-secondary select-none pointer-coarse:[-webkit-touch-callout:none] {renaming
			? 'z-10 overflow-visible'
			: 'overflow-hidden'} {strip ? '' : 'aspect-square'}"
		style:width={strip ? `${size}px` : undefined}
		style:height={strip ? `${size}px` : undefined}
		role="option"
		tabindex="-1"
		aria-selected={selected}
		aria-label={item.name}
		title={item.name}
		data-file-path={item.path}
		onpointerdown={(event) => {
			if (event.pointerType !== 'touch') cursor.activePath = item.path;
		}}
		onclick={(event) => click(item, event)}
		ondblclick={() => open(item)}
		oncontextmenu={(event) => openMenu(item, event)}
	>
		<MediaTile {item} {selected} active={shownActive === item.path} {size} />
		{#if renaming && renameEditor}
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div
				class="absolute inset-x-0.5 bottom-0.5 z-10 rounded bg-surface-primary/95 p-0.5 shadow"
				onclick={(event) => event.stopPropagation()}
				ondblclick={(event) => event.stopPropagation()}
			>
				{#await import('../InlineNameEditor.svelte') then { default: InlineNameEditor }}
					<InlineNameEditor
						value={renameEditor.name}
						isDir={renameEditor.isDir}
						problem={renameEditor.problem}
						align="center"
						oninput={renameEditor.oninput}
						oncommit={() => {
							renameEditor.oncommit();
							view?.focus({ preventScroll: true });
						}}
						oncancel={() => {
							renameEditor.oncancel();
							view?.focus({ preventScroll: true });
						}}
					/>
				{/await}
			</div>
		{/if}
	</div>
{/snippet}

<div class="flex h-full min-h-0 flex-col bg-surface-primary">
	{#if items.length > 0}
		<div
			class="flex shrink-0 gap-4 overflow-x-auto border-b border-border-secondary px-3"
			role="tablist"
			aria-label="Kinds"
		>
			{#each tabs as entry (entry.value)}
				<button
					type="button"
					role="tab"
					aria-selected={tab === entry.value}
					class="shrink-0 cursor-pointer py-2 text-xs whitespace-nowrap {tab === entry.value
						? 'font-semibold text-text-primary'
						: 'text-text-muted hover:text-text-secondary'}"
					onclick={() => selectTab(entry.value)}
				>
					{entry.label}{entry.count === null ? '' : ` ${entry.count.toLocaleString('en-US')}`}
				</button>
			{/each}
		</div>
	{/if}

	<div
		bind:this={view}
		bind:clientWidth={width}
		class="file-surface relative min-h-0 flex-1 overflow-y-auto outline-none"
		role="listbox"
		tabindex="0"
		aria-label={source.kind === 'search' ? 'Search results' : 'Items'}
		aria-multiselectable="true"
		onkeydown={keydown}
		onfocus={() => {
			if (cursor.activePath === null && ordered[0]) cursor.activePath = ordered[0].path;
		}}
		{@attach holdItems((path) => {
			const held = ordered.find((item) => item.path === path);
			if (held) cursor.hold(held);
		})}
	>
		{#if spinner.value && items.length === 0}
			<div class="absolute inset-0 flex items-center justify-center"><Spinner /></div>
		{:else if data.fileListError && items.length === 0}
			<PaneMessage error message={data.fileListError}>
				<button
					type="button"
					class="app-button"
					data-variant="secondary"
					data-size="sm"
					onclick={() => (list ? void list.refresh() : void data.reload())}
				>
					Retry
				</button>
			</PaneMessage>
		{:else if items.length === 0 && !loading}
			<p class="m-0 p-6 text-center text-[13px] text-text-muted">{data.emptyListMessage}</p>
		{:else}
			{#if tiles.length > 0}
				{#if strip}
					<div class="flex gap-1 overflow-x-auto px-3 py-2">
						{#each tiles as item (item.path)}{@render tile(item, 88)}{/each}
					</div>
				{:else}
					<div
						class="grid [grid-template-columns:repeat(auto-fill,minmax(7rem,1fr))] gap-0.5 px-3 py-2"
					>
						{#each tiles as item (item.path)}{@render tile(item, TILE)}{/each}
					</div>
				{/if}
			{/if}
			{#each lines as item (item.path)}
				<!-- svelte-ignore a11y_click_events_have_key_events -->
				<div
					class="h-12 cursor-default select-none pointer-coarse:[-webkit-touch-callout:none]"
					role="option"
					tabindex="-1"
					aria-selected={selection.paths.has(item.path)}
					data-file-path={item.path}
					onpointerdown={(event) => {
						if (event.pointerType !== 'touch') cursor.activePath = item.path;
					}}
					onclick={(event) => click(item, event)}
					ondblclick={() => open(item)}
					oncontextmenu={(event) => openMenu(item, event)}
				>
					<ItemRow
						{item}
						match={matches.get(item.path)}
						{query}
						folder={folderOf(item)}
						selected={selection.paths.has(item.path)}
						active={shownActive === item.path}
						{renameEditor}
					/>
				</div>
			{/each}
		{/if}
	</div>

	{#if missing.length > 0}
		<div
			class="browse-chrome flex shrink-0 items-center gap-3 border-t border-border-secondary px-3 py-1.5 text-xs text-text-secondary"
		>
			<span class="min-w-0 flex-1 truncate" title={missingNames.join('\n')}>
				{missingNames.length === 1
					? `${missingNames[0]} is gone or can no longer be opened.`
					: `${missingNames.length} items are gone or can no longer be opened: ${missingNames.join(', ')}`}
			</span>
			<Button
				variant="secondary"
				size="sm"
				disabled={removing}
				onclick={() => void removeMissing()}
			>
				Remove from collection
			</Button>
		</div>
	{:else if list?.state.kind === 'ready' && list.state.limited}
		<div
			class="browse-chrome shrink-0 border-t border-border-secondary px-3 py-2 text-xs text-text-secondary"
		>
			Showing the first {LIST_LIMIT.toLocaleString('en-US')} items.
		</div>
	{/if}
</div>

{#if menu}
	{@const at = menu}
	{#await import('../FileContextMenu.svelte') then { default: FileContextMenu }}
		<FileContextMenu
			items={at.items}
			canPaste={files.canPaste}
			favoritePaths={files.favoritePaths}
			canCreate={data.canCreate}
			readOnly={data.isReadOnly}
			listing={location.place.kind}
			selectable={at.selectable}
			x={at.x}
			y={at.y}
			onSelect={(action) => {
				if (action === 'select') selection.set(new SvelteSet(at.items.map((entry) => entry.path)));
				else void files.handleContextMenuAction(action, at.items);
				menu = null;
				view?.focus({ preventScroll: true });
			}}
			onClose={() => {
				menu = null;
				view?.focus({ preventScroll: true });
			}}
		/>
	{:catch}
		<LoadError label="item menu" onClose={() => (menu = null)} />
	{/await}
{/if}
