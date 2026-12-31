<script lang="ts">
	/**
	 * FileList component with sortable columns - FilePilot style
	 */
	import type { Listing } from '#lib/browse/browsePlace.js';

	import {
		startFileDrag,
		endFileDrag,
		isDragged,
		type FileDropTarget
	} from '#lib/browse/fileDrag.js';
	import type { FileInfo } from '#lib/api/files.js';
	import { DEFAULT_SORT_BY, DEFAULT_SORT_DIR } from '#lib/browse/sortFiles.js';
	import type { SortField, SortDir } from '#lib/types/files.js';
	import { formatFileSize } from '#lib/utils/format.js';
	import { fileDate } from '#lib/utils/dateFormat.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { getFileTypeDescription, getFileIcon, getFileTint } from '#lib/utils/fileTypes.js';
	import { SvelteSet } from 'svelte/reactivity';
	import { untrack } from 'svelte';
	import Spinner from '#lib/components/ui/Spinner.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import { Ellipsis, FolderOpen } from 'lucide-svelte';
	import { CONFIG } from '#lib/config.js';
	import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';
	import { createFixedRowWindow } from '#lib/utils/fixedRowWindow.svelte.js';
	import { ViewCursor } from '#lib/browse/viewCursor.svelte.js';
	import { LazyRubberBand } from '#lib/browse/lazyRubberBand.svelte.js';
	import { isMiddleButton, openInNewTab } from '#lib/browse/newTab.js';
	import { opensAsFolder } from '#lib/browse/links.js';
	// A hidden item's contents are greyed, not its row, so its selection shows as strongly.
	import { isHidden } from '#lib/browse/hidden.js';
	import { dragScrollStep } from '#lib/browse/springLoad.js';
	import { DEFAULT_ZOOM, listMetrics, narrowListMetrics } from '#lib/browse/zoom.js';
	import type { FolderAppearance } from '#lib/browse/folderLooks.js';
	import FolderGlyph from './FolderGlyph.svelte';
	import type { RenameEditor } from '#lib/browse/renameEditor.js';
	import { hoverPoint, type HoverTarget } from '#lib/browse/hoverPoint.js';
	import { ColumnTable } from '#lib/browse/columnTable.svelte.js';
	import type { Column } from '#lib/browse/columns.js';
	import ColumnHeader from './ColumnHeader.svelte';
	import { holdItems, touchScreen } from '#lib/browse/touch.svelte.js';

	const PLAIN_FOLDER: FolderAppearance = { color: null, emblem: null, emblemColor: null };

	let {
		items = [],
		viewKey,
		folderPath,
		listingRevision = 0,
		sortBy = DEFAULT_SORT_BY,
		sortDir = DEFAULT_SORT_DIR,
		emptyMessage = 'This folder is empty',
		selectedPaths = new SvelteSet<string>(),
		revealPath = null,
		onRevealed,
		isLoading = false,
		zoom = DEFAULT_ZOOM,
		cutPaths = new SvelteSet<string>(),
		favoritePaths = new SvelteSet<string>(),
		canPaste = false,
		canCreate = false,
		readOnly = false,
		listing = 'folder',
		showFileExtensions = true,
		previewOnSingleClick = false,
		selectionCheckboxes = true,
		fileIconTints = false,
		dropTarget,
		folderAppearance = () => PLAIN_FOLDER,
		hover,
		renameEditor = null,
		onItemClick,
		onFolderHover,
		onSortChange,
		onSelectionChange,
		onContextMenuAction
	}: {
		items?: FileInfo[];
		viewKey: string;
		/** The folder shown, or searched; its server has the rows' share links. */
		folderPath: string;
		/** Changes each time the server confirms the listing shown. */
		listingRevision?: number;
		/** Null: the items keep the order they came in, as Recent's do until a sort is picked. */
		sortBy?: SortField | null;
		sortDir?: SortDir;
		emptyMessage?: string;
		selectedPaths?: Set<string>;
		revealPath?: string | null;
		onRevealed?: () => void;
		isLoading?: boolean;
		/** The list's zoom step. */
		zoom?: number;
		cutPaths?: Set<string>;
		favoritePaths?: Set<string>;
		canPaste?: boolean;
		canCreate?: boolean;
		readOnly?: boolean;
		/** Where the items are listed; only a folder takes new items. */
		listing?: Listing;
		showFileExtensions?: boolean;
		previewOnSingleClick?: boolean;
		selectionCheckboxes?: boolean;
		/** Files take their kind's colour; see `getFileTint`. */
		fileIconTints?: boolean;
		dropTarget?: FileDropTarget;
		/** How a folder is drawn: its colour and emblem. */
		folderAppearance?: (path: string) => FolderAppearance;
		/** The hover card; without it, a row's native tooltip names the item. */
		hover?: HoverTarget;
		/** The item being renamed in place, if any. */
		renameEditor?: RenameEditor | null;
		onItemClick?: (item: FileInfo) => void;
		/** Path of the folder under the pointer, or null once it leaves */
		onFolderHover?: (path: string | null) => void;
		onSortChange?: (field: SortField, dir: SortDir) => void;
		onSelectionChange?: (paths: Set<string>) => void;
		onContextMenuAction?: (action: string, items: FileInfo[]) => void;
	} = $props();

	const showSpinner = createDelayedFlag(() => isLoading, CONFIG.ui.spinnerDelayMs);
	const LIST_HEADER_HEIGHT = 32;
	const columns = new ColumnTable();
	const observeColumns = columns.observe;
	const SORTABLE = ['name', 'size', 'type', 'modified'] as const satisfies readonly Column[];
	const SORT_FIELDS: Record<(typeof SORTABLE)[number], SortField> = {
		name: 'name',
		size: 'size',
		type: 'type',
		modified: 'modTime'
	};
	const sortedColumn = $derived(SORTABLE.find((column) => SORT_FIELDS[column] === sortBy) ?? null);
	let tableElement = $state<HTMLTableElement | null>(null);
	const metrics = $derived(
		columns.narrow ? narrowListMetrics(listMetrics(zoom)) : listMetrics(zoom)
	);
	const cursor = new ViewCursor(() => ({
		items,
		selectedPaths,
		onSelectionChange,
		onContextMenuAction
	}));
	const activeItemIndex = $derived(cursor.activeIndex);
	$effect(() => cursor.follow(selectedPaths));
	const band = new LazyRubberBand(() => ({
		itemsTop: LIST_HEADER_HEIGHT,
		layout: () => ({ kind: 'list', rowHeight: metrics.rowHeight }),
		items: () => items,
		selected: () => selectedPaths,
		select: (paths) => onSelectionChange?.(paths),
		focus: focusTable
	}));
	const attachBand = band.attach;
	const rowWindow = createFixedRowWindow({
		items: () => items,
		itemKey: (item) => item.path,
		viewKey: () => viewKey,
		isReady: () => !isLoading,
		rowHeight: () => metrics.rowHeight,
		itemOffset: () => LIST_HEADER_HEIGHT,
		viewportOffset: () => LIST_HEADER_HEIGHT,
		revealKey: () => renameEditor?.path ?? revealPath,
		onReveal: () => {
			if (renameEditor) return;
			focusTable();
			onRevealed?.();
		}
	});
	const attachRowWindow = rowWindow.attach;
	type ShareStatusModule = typeof import('#lib/stores/shareStatus.svelte.js');
	type ShareModuleState =
		{ kind: 'idle' } | { kind: 'ready'; module: ShareStatusModule } | { kind: 'failed' };
	// Loaded lazily because both share columns are off by default.
	let shareModule = $state.raw<ShareModuleState>({ kind: 'idle' });
	let loadingShareModule: Promise<ShareStatusModule> | null = null;
	const showsShared = $derived(columns.shows('shared'));
	const showsExpiry = $derived(columns.shows('expiry'));
	let hadShared = false;
	let hadExpiry = false;
	let refreshedShareKey: string | null = null;
	// Each load the server confirms, or turning either share column on, asks again so links made or
	// ended elsewhere show up. Sorting, filtering, hiding a column and resizing do not.
	$effect(() => {
		const shared = showsShared;
		const expiry = showsExpiry;
		const turnedOn = (shared && !hadShared) || (expiry && !hadExpiry);
		hadShared = shared;
		hadExpiry = expiry;
		if (isLoading) {
			refreshedShareKey = null;
			return;
		}
		if (!shared && !expiry) return;
		const path = folderPath;
		const key = `${path}\0${listingRevision}`;
		const loaded = shareModule;
		if (loaded.kind !== 'ready') {
			if (loaded.kind === 'idle' && !loadingShareModule) {
				loadingShareModule = import('#lib/stores/shareStatus.svelte.js');
				void loadingShareModule.then(
					(module) => {
						shareModule = { kind: 'ready', module };
					},
					() => {
						loadingShareModule = null;
						shareModule = { kind: 'failed' };
					}
				);
			}
			return;
		}
		if (!turnedOn && key === refreshedShareKey) return;
		refreshedShareKey = key;
		untrack(() => loaded.module.shareStatusStore.refresh(path));
	});
	$effect(() => {
		const path = cursor.activePath;
		if (path === null || items.some((item) => item.path === path)) return;
		untrack(() => {
			cursor.activePath = null;
		});
	});

	// Context menu state
	let contextMenu = $state<{
		x: number;
		y: number;
		items: FileInfo[];
		selectable?: boolean;
	} | null>(null);
	const touch = $derived(touchScreen.current);
	/** Touch selection: rows show round checks, and a tap picks instead of opening. */
	const selecting = $derived(touch && cursor.selecting);
	// The round checks load with the first selection. Until they do, or if they fail, rows keep
	// their icons and the selected background still marks what is picked.
	let RoundCheck = $state.raw<typeof import('./RoundCheck.svelte').default>();
	$effect(() => {
		if (selecting && !RoundCheck)
			import('./RoundCheck.svelte').then(
				(module) => (RoundCheck = module.default),
				() => {}
			);
	});
	// Fingers select by long press, so the setting's checkboxes are for a mouse.
	const showCheckboxes = $derived(selectionCheckboxes && !touch);
	// The keyboard cursor's mark means nothing to a finger.
	const shownActive = $derived(touch ? -1 : activeItemIndex);

	function handleSort(column: Column) {
		const sortable = SORTABLE.find((candidate) => candidate === column);
		if (!sortable) return;
		const field = SORT_FIELDS[sortable];
		if (sortBy === field) {
			const newDir = sortDir === 'asc' ? 'desc' : 'asc';
			onSortChange?.(field, newDir);
		} else {
			onSortChange?.(field, 'asc');
		}
	}

	function handleRowClick(item: FileInfo, event: MouseEvent) {
		focusTable();
		if (touchScreen.finger) {
			if (cursor.tap(item) === 'open') onItemClick?.(item);
			return;
		}
		if (cursor.click(item, event) !== 'replaced') return;
		// A plain click opens a folder, or a file when Settings preview on one click.
		if (opensAsFolder(item) || previewOnSingleClick) onItemClick?.(item);
	}

	function handleCheck(item: FileInfo) {
		cursor.toggle(item);
		// Keyboard navigation stays on the table instead of the checkbox.
		focusTable();
	}

	function handleDoubleClick(item: FileInfo) {
		// A tap already opened it.
		if (touchScreen.finger || (previewOnSingleClick && !opensAsFolder(item))) return;
		onItemClick?.(item);
	}

	function focusTable() {
		tableElement?.focus({ preventScroll: true });
	}

	function handleTableFocus() {
		if (items.length === 0 || cursor.activePath !== null) return;
		const firstVisible = Math.min(items.length - 1, rowWindow.firstVisibleRow);
		cursor.activePath = items[firstVisible]?.path ?? null;
	}

	function handleViewportScroll() {
		rowWindow.onScroll();
	}

	/** The Menu key: the selection's menu by its item, or the folder's when nothing is picked. */
	function handleKeyboardContextMenu() {
		if (!tableElement) return;
		const targetItems = cursor.targets();
		const activeIsVisible =
			activeItemIndex >= rowWindow.firstVisibleRow && activeItemIndex < rowWindow.lastVisibleRow;
		const activeCell =
			activeIsVisible && targetItems.length > 0
				? tableElement.querySelector<HTMLElement>(`#file-list-cell-${activeItemIndex}`)
				: null;
		const bounds =
			activeCell?.getBoundingClientRect() ??
			tableElement.parentElement?.getBoundingClientRect() ??
			tableElement.getBoundingClientRect();
		contextMenu = {
			x: Math.min(Math.max(0, bounds.left + 40), Math.max(0, window.innerWidth - 1)),
			y: Math.min(Math.max(0, bounds.top + 8), Math.max(0, window.innerHeight - 1)),
			items: targetItems
		};
	}

	function handleGridKeyDown(event: KeyboardEvent) {
		if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
			event.preventDefault();
			handleKeyboardContextMenu();
			return;
		}

		const target = event.target instanceof HTMLElement ? event.target : null;
		if (target?.closest('[data-file-header="true"]') || items.length === 0) return;

		const moved = cursor.key(
			event,
			{ grid: false, columns: 1, page: Math.max(1, rowWindow.visibleRowCount) },
			performance.now()
		);
		if (moved.kind !== 'ignored') {
			event.preventDefault();
			if (moved.kind === 'moved') rowWindow.scrollToItem(moved.index);
			return;
		}

		const item = items[activeItemIndex];
		if (event.key === 'Enter' && !event.altKey && item) {
			event.preventDefault();
			onItemClick?.(item);
			return;
		}

		let action: 'delete' | 'rename' | 'copy' | 'cut' | 'paste' | null = null;
		if (event.key === 'Delete') action = 'delete';
		else if (event.key === 'F2') action = 'rename';
		else if ((event.key === 'c' || event.key === 'C') && (event.ctrlKey || event.metaKey)) {
			action = 'copy';
		} else if ((event.key === 'x' || event.key === 'X') && (event.ctrlKey || event.metaKey)) {
			action = 'cut';
		} else if ((event.key === 'v' || event.key === 'V') && (event.ctrlKey || event.metaKey)) {
			action = 'paste';
		}
		if (!action) return;

		const targetItems = cursor.targets();
		if (targetItems.length === 0) return;
		event.preventDefault();
		onContextMenuAction?.(action, targetItems);
	}

	function openItemMenu(item: FileInfo, x: number, y: number) {
		focusTable();
		// A mouse's right-click on a tablet picks the item, as it does on a desktop.
		if (touchScreen.finger) {
			// A finger's menu leaves the selection, and selection mode, as they were.
			contextMenu = { x, y, items: cursor.menuTargets(item), selectable: !selecting };
			return;
		}
		// Opening the menu on an item that is not picked picks only it.
		cursor.point(item);
		const selectedItems = items.filter((i) => selectedPaths.has(i.path) || i.path === item.path);
		contextMenu = { x, y, items: selectedItems.length > 0 ? selectedItems : [item] };
	}

	function handleContextMenu(item: FileInfo, event: MouseEvent) {
		event.preventDefault();
		openItemMenu(item, event.clientX, event.clientY);
	}

	/** The ⋯ button: iOS fires no `contextmenu` on a long press, so touch needs a tap target. */
	function handleMoreClick(item: FileInfo, event: MouseEvent & { currentTarget: HTMLElement }) {
		event.stopPropagation();
		const bounds = event.currentTarget.getBoundingClientRect();
		openItemMenu(item, bounds.left, bounds.bottom + 4);
	}

	function handleBackgroundContextMenu(event: MouseEvent) {
		const target = event.target instanceof HTMLElement ? event.target : null;
		if (target?.closest('[data-file-row="true"], [data-file-header="true"]')) return;

		event.preventDefault();
		onSelectionChange?.(new SvelteSet<string>());
		contextMenu = {
			x: event.clientX,
			y: event.clientY,
			items: []
		};
	}

	function handleContextMenuClose() {
		contextMenu = null;
		// The menu item that had focus is about to be removed.
		focusTable();
	}

	function handleContextMenuSelect(action: string) {
		if (contextMenu && action === 'select') {
			onSelectionChange?.(new SvelteSet(contextMenu.items.map((entry) => entry.path)));
		} else if (contextMenu && onContextMenuAction) {
			onContextMenuAction(action, contextMenu.items);
		}
		contextMenu = null;
		focusTable();
	}

	function isSelected(path: string): boolean {
		return selectedPaths.has(path);
	}

	function isCut(path: string): boolean {
		return cutPaths.has(path);
	}

	function getDisplayName(item: FileInfo): string {
		if (showFileExtensions || item.isDir) return item.name;

		const dotIndex = item.name.lastIndexOf('.');
		return dotIndex > 0 ? item.name.slice(0, dotIndex) : item.name;
	}

	const tdClass = 'px-3 py-0 align-middle border-b border-border-secondary text-text-primary';
	const clippedCellClass = 'block overflow-hidden text-ellipsis whitespace-nowrap';

	function metaCell(
		item: FileInfo,
		column: Exclude<Column, 'name'>
	): { text: string; title: string } {
		if (column === 'shared' || column === 'expiry') {
			if (shareModule.kind === 'ready') return shareModule.module.shareCell(item.path, column);
			if (shareModule.kind === 'failed') return { text: '—', title: 'Could not load share status' };
			return { text: '', title: '' };
		}
		const text =
			column === 'size'
				? item.isDir
					? '—'
					: formatFileSize(item.size)
				: column === 'type'
					? item.isDir
						? 'Folder'
						: getFileTypeDescription(item.name)
					: fileDate(
							item.modTime,
							settingsStore.current.dateFormat,
							settingsStore.current.listShowTime
						);
		return { text, title: text };
	}

	/** The line under a name in the one-column list: what the Size and Modified columns say. */
	function narrowDetails(item: FileInfo): string {
		const modified = metaCell(item, 'modified').text;
		return item.isDir ? modified : `${metaCell(item, 'size').text} · ${modified}`;
	}
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	class="file-surface relative h-full w-full overflow-auto bg-surface-primary [overflow-anchor:none]"
	use:attachRowWindow
	use:observeColumns
	{@attach holdItems((path) => {
		const held = items.find((item) => item.path === path);
		if (held) cursor.hold(held);
	})}
	use:attachBand={viewKey}
	onscroll={handleViewportScroll}
	ondragovercapture={(event) => {
		// Near the top or bottom, a drag scrolls the view; the drop is the pane's to take.
		const view = event.currentTarget;
		const bounds = view.getBoundingClientRect();
		view.scrollTop += dragScrollStep(event.clientY, bounds.top + LIST_HEADER_HEIGHT, bounds.bottom);
	}}
	oncontextmenu={handleBackgroundContextMenu}
>
	{#if band.rect}
		<div
			class="pointer-events-none absolute z-[6] rounded-[2px] border border-accent bg-accent/15"
			style:left="{band.rect.left}px"
			style:top="{band.rect.top}px"
			style:width="{band.rect.width}px"
			style:height="{band.rect.height}px"
			aria-hidden="true"
		></div>
	{/if}

	{#if showSpinner.value}
		<div class="absolute inset-0 z-10 flex items-center justify-center bg-surface-primary/80">
			<Spinner />
		</div>
	{/if}

	<table
		bind:this={tableElement}
		class="w-full table-fixed border-collapse text-[13px] leading-5 outline-none"
		style:min-width="{columns.minWidth}px"
		role="grid"
		tabindex="0"
		aria-busy={isLoading}
		aria-rowcount={items.length + (items.length === 0 && !isLoading ? 2 : 1)}
		aria-colcount={columns.specs.length}
		aria-multiselectable="true"
		aria-activedescendant={activeItemIndex >= 0 &&
		activeItemIndex >= rowWindow.itemStart &&
		activeItemIndex < rowWindow.itemEnd &&
		activeItemIndex < items.length
			? `file-list-cell-${activeItemIndex}`
			: undefined}
		onfocusin={handleTableFocus}
		onkeydown={handleGridKeyDown}
	>
		<ColumnHeader
			{columns}
			table={tableElement}
			height={LIST_HEADER_HEIGHT}
			sortedBy={sortedColumn}
			{sortDir}
			sortable={SORTABLE}
			onSort={handleSort}
		/>
		<tbody>
			{#if items.length === 0 && !isLoading}
				<tr aria-rowindex="2">
					<td colspan={columns.specs.length} class="px-3 py-12">
						<div class="flex flex-col items-center gap-2 text-text-muted">
							<FolderOpen size={32} class="opacity-50" />
							<span class="text-[13px]">{emptyMessage}</span>
						</div>
					</td>
				</tr>
			{:else}
				{#if rowWindow.beforeSize > 0}
					<tr aria-hidden="true" style={`height: ${rowWindow.beforeSize}px`}>
						<td
							colspan={columns.specs.length}
							class="border-0 p-0"
							style={`height: ${rowWindow.beforeSize}px`}
						></td>
					</tr>
				{/if}
				{#each items.slice(rowWindow.itemStart, rowWindow.itemEnd) as item, visibleOffset (item.path)}
					{@const itemIndex = rowWindow.itemStart + visibleOffset}
					{@const folder = opensAsFolder(item)}
					{@const IconComponent = getFileIcon(item.name, folder)}
					{@const displayName = getDisplayName(item)}
					{@const secondaryText = isSelected(item.path)
						? 'text-text-primary'
						: 'text-text-secondary'}
					{@const greyed = isHidden(item) && renameEditor?.path !== item.path ? 'opacity-60' : ''}
					<tr
						style={`height: ${metrics.rowHeight}px`}
						class="cursor-default transition-colors duration-50 pointer-coarse:select-none pointer-coarse:[-webkit-touch-callout:none] {isSelected(
							item.path
						)
							? 'bg-selection hover:bg-selection-hover'
							: shownActive === itemIndex
								? 'bg-surface-secondary'
								: 'hover:bg-surface-secondary'} {shownActive === itemIndex
							? 'shadow-[inset_2px_0_0_var(--color-accent)]'
							: ''} {isCut(item.path) ? 'opacity-50' : ''}"
						onpointerdown={(event) => {
							// A finger that lands to scroll leaves the cursor where it was.
							if (event.pointerType !== 'touch') cursor.activePath = item.path;
						}}
						onclick={(e) => handleRowClick(item, e)}
						onpointerenter={(event) => {
							if (item.isDir) onFolderHover?.(item.path);
							hover?.rest(item, hoverPoint(event));
						}}
						onpointermove={(event) => hover?.rest(item, hoverPoint(event))}
						onpointerleave={() => {
							onFolderHover?.(null);
							hover?.hide();
						}}
						ondblclick={() => handleDoubleClick(item)}
						class:ring-1={dropTarget?.overPath === item.path}
						class:ring-accent={dropTarget?.overPath === item.path}
						draggable={!!dropTarget && !touchScreen.finger}
						ondragstart={(event) => {
							if (!event.dataTransfer) return;
							const selected = selectedPaths.has(item.path)
								? items.filter((entry) => selectedPaths.has(entry.path))
								: [item];
							startFileDrag(event.dataTransfer, selected);
						}}
						ondragend={endFileDrag}
						ondragover={(event) => {
							if (isDragged(item.path)) {
								dropTarget?.refuse(event);
								return;
							}
							if (item.isDir && dropTarget?.over(event, item.path)) event.stopPropagation();
						}}
						ondragleave={(event) => item.isDir && dropTarget?.leave(event)}
						ondrop={(event) => {
							if (isDragged(item.path)) dropTarget?.refuse(event);
							else if (item.isDir) dropTarget?.drop(event, item.path);
						}}
						oncontextmenu={(e) => handleContextMenu(item, e)}
						tabindex="-1"
						aria-rowindex={itemIndex + 2}
						aria-selected={isSelected(item.path)}
						data-file-row="true"
						onmousedown={(event) => {
							if (isMiddleButton(event) && folder) event.preventDefault();
						}}
						onauxclick={(event) => {
							if (isMiddleButton(event) && folder) openInNewTab(item.path);
						}}
						data-file-path={item.path}
					>
						{#each columns.specs as spec (spec.column)}
							{#if spec.column === 'name'}
								<td id={`file-list-cell-${itemIndex}`} class={tdClass}>
									<div class="flex min-w-0 items-center gap-2 {greyed}">
										<span
											style:width="{metrics.icon + 4}px"
											style:height="{metrics.icon + 4}px"
											style:color={fileIconTints ? getFileTint(item.name, folder) : null}
											class="group/icon relative flex shrink-0 items-center justify-center {folder
												? 'text-folder'
												: 'text-text-secondary'}"
										>
											{#if selecting && RoundCheck}
												<!-- While touch selection lasts, each icon turns into its round check. -->
												<RoundCheck checked={isSelected(item.path)} size={metrics.icon} />
											{:else}
												<span
													class="flex items-center justify-center {showCheckboxes
														? isSelected(item.path)
															? 'invisible'
															: 'group-hover/icon:invisible'
														: ''}"
												>
													{#if folder}
														<FolderGlyph size={metrics.icon} {...folderAppearance(item.path)} />
													{:else}
														<IconComponent size={metrics.icon} />
													{/if}
												</span>
											{/if}
											{#if showCheckboxes}
												<!-- Selected items keep their checkbox after the pointer leaves. -->
												<input
													type="checkbox"
													tabindex="-1"
													checked={isSelected(item.path)}
													aria-label={`Select ${item.name}`}
													class="absolute inset-0.5 m-0 cursor-pointer accent-accent {isSelected(
														item.path
													)
														? ''
														: 'opacity-0 group-hover/icon:opacity-100'}"
													onclick={(event) => event.stopPropagation()}
													ondblclick={(event) => event.stopPropagation()}
													onchange={() => handleCheck(item)}
												/>
											{/if}
										</span>
										{#if renameEditor?.path === item.path}
											{#await import('./InlineNameEditor.svelte') then { default: InlineNameEditor }}
												<InlineNameEditor
													value={renameEditor.name}
													isDir={renameEditor.isDir}
													problem={renameEditor.problem}
													oninput={renameEditor.oninput}
													oncommit={() => {
														renameEditor.oncommit();
														focusTable();
													}}
													oncancel={() => {
														renameEditor.oncancel();
														focusTable();
													}}
												/>
											{/await}
										{:else if columns.narrow}
											<span class="flex min-w-0 flex-1 flex-col">
												<span class={clippedCellClass}>{displayName}</span>
												<span class="{clippedCellClass} text-xs {secondaryText}">
													{narrowDetails(item)}
												</span>
											</span>
										{:else}
											<span
												class="{clippedCellClass} min-w-0 flex-1"
												title={hover ? undefined : item.name}
											>
												{displayName}
											</span>
										{/if}
										{#if onContextMenuAction && !selecting}
											<button
												type="button"
												tabindex="-1"
												aria-label={`More actions for ${item.name}`}
												aria-haspopup="menu"
												class="-my-1 hidden h-8 w-8 shrink-0 items-center justify-center rounded text-text-secondary active:bg-surface-tertiary pointer-coarse:flex"
												onclick={(event) => handleMoreClick(item, event)}
												ondblclick={(event) => event.stopPropagation()}
											>
												<Ellipsis size={16} />
											</button>
										{/if}
									</div>
								</td>
							{:else}
								{@const cell = metaCell(item, spec.column)}
								<td
									class="{tdClass} {secondaryText} {spec.column === 'size'
										? 'text-right tabular-nums'
										: ''}"
								>
									<span class="{clippedCellClass} {greyed}" title={cell.title}>{cell.text}</span>
								</td>
							{/if}
						{/each}
					</tr>
				{/each}
				{#if rowWindow.afterSize > 0}
					<tr aria-hidden="true" style={`height: ${rowWindow.afterSize}px`}>
						<td
							colspan={columns.specs.length}
							class="border-0 p-0"
							style={`height: ${rowWindow.afterSize}px`}
						></td>
					</tr>
				{/if}
			{/if}
		</tbody>
	</table>
</div>

{#if (showsShared || showsExpiry) && shareModule.kind === 'failed'}
	<LoadError label="share status" />
{/if}

<!-- Context Menu -->
{#if contextMenu}
	{#await import('./FileContextMenu.svelte') then { default: FileContextMenu }}
		<FileContextMenu
			items={contextMenu.items}
			{canPaste}
			{favoritePaths}
			{canCreate}
			{readOnly}
			{listing}
			selectable={contextMenu.selectable}
			x={contextMenu.x}
			y={contextMenu.y}
			onSelect={handleContextMenuSelect}
			onClose={handleContextMenuClose}
		/>
	{:catch}
		<LoadError label="file context menu" onClose={handleContextMenuClose} />
	{/await}
{/if}
