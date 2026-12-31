<script lang="ts">
	/**
	 * Sidebar component - navigation panel with drives, places, and favorites
	 */
	import {
		ChevronDown,
		Clock,
		LayoutTemplate,
		Download,
		FileText,
		Folder,
		HardDrive,
		Image,
		Images,
		Layers,
		Monitor,
		Music,
		LayoutDashboard,
		Star,
		Trash2,
		Users,
		Video,
		X
	} from 'lucide-svelte';
	import DeploymentIcon from './desktop/DeploymentIcon.svelte';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { rootLabel } from '#lib/browse/rootLabel.js';
	import type { Snippet } from 'svelte';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import type { MountPoint } from '#lib/api/files.js';
	import { draggedSources, type FileDropTarget } from '#lib/browse/fileDrag.js';
	import type { Place } from '#lib/browse/placeMenu.js';
	import { hoverPoint, type SidebarHover } from '#lib/browse/hoverPoint.js';
	import type { BrowsePlace } from '#lib/browse/browsePlace.js';

	type Page = Exclude<BrowsePlace, { kind: 'folder' }>;

	interface Props {
		currentPath?: string;
		/** Where the view is; a page that is no folder marks its own row. */
		place?: BrowsePlace;
		/** Opens Recent, the gallery, Shared with me or Trash; without it, none are listed. */
		onPlace?: (page: Page) => void;
		devices?: Snippet<[itemClass: string, navigate: (path: string) => void]>;
		roots?: MountPoint[];
		onNavigate?: (path: string) => void;
		/** Path of the folder under the pointer, or null once it leaves */
		onFolderHover?: (path: string | null) => void;
		/** The pointer is on a drive, place or favorite, or null once it leaves or presses; its card waits for it to rest. */
		onRowHover?: (row: SidebarHover | null) => void;
		/** On narrow windows the sidebar is a drawer, shown only while this is true. */
		open?: boolean;
		onClose?: () => void;
		/** Drives, places and favorites take dropped files and open when a drag rests on them. */
		dropTarget?: FileDropTarget;
		/** Right-click on an entry: its place menu. */
		onPlaceMenu?: (place: Place, x: number, y: number) => void;
		/** A drive being renamed from its menu. */
		renamingDrive?: string | null;
		onRenameDrive?: (path: string, name: string | null) => void;
	}

	let {
		currentPath = '',
		place,
		onPlace,
		devices,
		roots = [],
		onNavigate,
		onFolderHover,
		onRowHover,
		open = false,
		onClose,
		dropTarget,
		onPlaceMenu,
		renamingDrive = null,
		onRenameDrive
	}: Props = $props();

	function placeMenu(event: MouseEvent, place: Place) {
		event.preventDefault();
		onPlaceMenu?.(place, event.clientX, event.clientY);
	}
	// A favorite that is a drive or a place is listed there already.
	const favorites = $derived(
		settingsStore.current.favoriteFolders.filter(
			(folder) => !roots.some((root) => root.name === folder.path)
		)
	);

	/** Folders dragged from a BoxBox view, which Favorites can pin. */
	function draggedFolders(): { name: string; path: string }[] {
		return (draggedSources() ?? []).filter((source) => source.isDir);
	}
	let pinning = $state(false);

	const PLACE_ICONS: Record<string, typeof Folder> = {
		desktop: Monitor,
		downloads: Download,
		documents: FileText,
		music: Music,
		pictures: Image,
		videos: Video
	};

	const drives = $derived([
		{
			name: rootLabel(),
			path: '',
			serverIcon: undefined,
			icon: LayoutDashboard
		},
		...roots
			.filter((root) => root.kind !== 'place')
			.map((root) => ({
				// A name given on the drives page or here.
				name: settingsStore.current.driveNameOverrides[root.name] || (root.label ?? root.name),
				path: root.name,
				serverIcon: root.serverIcon,
				icon: HardDrive
			}))
	]);
	const templatesFolder = $derived(settingsStore.current.templatesFolder);
	// Recent is no folder, so it takes no drops and has no place menu.
	const places = $derived.by(() => {
		const list: { name: string; path: string; icon: typeof Folder }[] = [];
		for (const root of roots)
			if (root.kind === 'place')
				list.push({
					name: root.label ?? root.name,
					path: root.name,
					icon: PLACE_ICONS[root.name.toLowerCase()] ?? Folder
				});
		// A place's own folder is listed once, under its own name.
		if (templatesFolder && !roots.some((root) => root.name === templatesFolder))
			list.push({ name: 'Templates', path: templatesFolder, icon: LayoutTemplate });
		return list;
	});

	function rest(
		kind: 'drive' | 'place' | 'favorite',
		{ path, name }: { path: string; name: string },
		event: PointerEvent
	) {
		const at = hoverPoint(event);
		onRowHover?.(
			kind !== 'drive'
				? { kind: 'folder', folder: { kind, path, name }, at }
				: // Overview's row is the drives page, which shows every card already.
					path
					? { kind: 'drive', path, name, at }
					: null
		);
	}

	/** The pointer left a row or pressed it, so its card goes. */
	const unrest = () => onRowHover?.(null);

	function restOnRecent(event: PointerEvent) {
		onRowHover?.({ kind: 'folder', folder: { kind: 'recent' }, at: hoverPoint(event) });
	}

	// Shared with me and Trash are this server's; the desktop's own windows have neither.
	const web = !isLocalDesktop();
	const pageActive = (kind: Page['kind']) => place?.kind === kind;
	function openPage(page: Page) {
		onPlace?.(page);
		onClose?.();
	}

	function isActive(path: string): boolean {
		if (place && place.kind !== 'folder') return false;
		if (path === '') return currentPath === '';
		// "media" owns "media/movies" but not "media2".
		return currentPath === path || currentPath.startsWith(`${path}/`);
	}

	function handleNavigate(path: string) {
		onNavigate?.(path);
		onClose?.();
	}

	function handleKeydown(event: KeyboardEvent) {
		if (open && event.key === 'Escape') onClose?.();
	}

	// Collapsed sections state
	let drivesCollapsed = $state(false);
	let placesCollapsed = $state(false);
	let favoritesCollapsed = $state(false);

	const navItemClass =
		'w-full flex items-center gap-2.5 py-1.5 px-3 pl-5 bg-transparent border-none text-text-primary text-[13px] cursor-pointer text-left transition-colors duration-100 hover:bg-surface-secondary';
	const navItemActiveClass = 'bg-selection text-white hover:bg-selection-hover';

	function handleUnpin(path: string, event: MouseEvent) {
		event.stopPropagation();
		settingsStore.unpinFavoriteFolder(path);
	}
</script>

{#snippet heading(label: string, collapsed: boolean, toggle: () => void)}
	<button
		type="button"
		class="flex w-full cursor-pointer items-center gap-1.5 border-none bg-transparent px-3 py-2.5 text-left text-[11px] font-medium tracking-wide text-text-secondary uppercase hover:text-text-primary"
		onclick={toggle}
	>
		<ChevronDown
			size={14}
			class="shrink-0 transition-transform duration-150 {collapsed ? '-rotate-90' : ''}"
		/>
		<span>{label}</span>
	</button>
{/snippet}

{#snippet folderRow(
	kind: 'drive' | 'place' | 'favorite',
	item: { path: string; name: string; serverIcon?: MountPoint['serverIcon'] },
	Icon: typeof Folder
)}
	<button
		type="button"
		class:pr-9={kind === 'favorite'}
		class="{navItemClass} {isActive(item.path) ? navItemActiveClass : ''}"
		onclick={() => handleNavigate(item.path)}
		oncontextmenu={(event) => placeMenu(event, { kind, path: item.path })}
		class:ring-1={dropTarget?.overPath === item.path}
		class:ring-inset={dropTarget?.overPath === item.path}
		class:ring-accent={dropTarget?.overPath === item.path}
		ondragover={(event) => {
			if (item.path && dropTarget?.over(event, item.path)) event.stopPropagation();
		}}
		ondragleave={(event) => dropTarget?.leave(event)}
		ondrop={(event) => {
			if (item.path) dropTarget?.drop(event, item.path);
		}}
		onpointerenter={(event) => {
			if (item.path) onFolderHover?.(item.path);
			rest(kind, item, event);
		}}
		onpointermove={(event) => rest(kind, item, event)}
		onpointerleave={() => {
			onFolderHover?.(null);
			unrest();
		}}
		onpointerdown={unrest}
	>
		{#if item.serverIcon}<DeploymentIcon icon={item.serverIcon} />{:else}<Icon
				size={16}
				class="shrink-0 opacity-80"
			/>{/if}
		<span
			class:capitalize={kind === 'place'}
			class="flex-1 overflow-hidden text-ellipsis whitespace-nowrap"
		>
			{item.name}
		</span>
	</button>
{/snippet}

{#snippet pageRow(
	kind: 'gallery' | 'library' | 'shared-with-me' | 'trash',
	label: string,
	Icon: typeof Folder
)}
	<button
		type="button"
		class="{navItemClass} {pageActive(kind) ? navItemActiveClass : ''}"
		onclick={() => openPage({ kind })}
	>
		<Icon size={16} class="shrink-0 opacity-80" />{label}
	</button>
{/snippet}

<svelte:window onkeydown={handleKeydown} />

{#if open}
	<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
	<div class="fixed inset-0 z-[55] bg-black/40 md:hidden" onclick={onClose}></div>
{/if}

<aside
	class="browse-chrome {open
		? 'fixed inset-y-0 left-0 z-[60] flex shadow-2xl'
		: 'hidden'} w-[220px] min-w-[220px] flex-col overflow-x-hidden overflow-y-auto border-r border-border-secondary bg-surface-primary md:static md:z-auto md:flex md:shadow-none"
>
	<!-- Drives Section -->
	<div class="border-b border-border-secondary">
		{@render heading('Drives', drivesCollapsed, () => (drivesCollapsed = !drivesCollapsed))}
		{#if !drivesCollapsed}
			<div class="pb-2">
				{#each drives as drive (drive.path)}
					{#if renamingDrive !== null && renamingDrive === drive.path}
						<div class="px-3 py-1">
							<!-- Renaming is rare, so its field loads on first use. -->
							{#await import('./ui/InlineRename.svelte') then { default: InlineRename }}
								<InlineRename
									value={drive.name}
									onSave={(name) => onRenameDrive?.(drive.path, name || null)}
									onCancel={() => onRenameDrive?.(drive.path, drive.name)}
								/>
							{/await}
						</div>
					{:else}
						{@render folderRow('drive', drive, drive.icon)}
					{/if}
				{/each}
			</div>
		{/if}
	</div>

	{#if onPlace || places.length > 0}
		<!-- Places Section -->
		<div class="border-b border-border-secondary">
			{@render heading('Places', placesCollapsed, () => (placesCollapsed = !placesCollapsed))}
			{#if !placesCollapsed}
				<div class="pb-2">
					{#if onPlace}
						<button
							type="button"
							class="{navItemClass} {pageActive('recent') ? navItemActiveClass : ''}"
							onclick={() => openPage({ kind: 'recent' })}
							onpointerenter={restOnRecent}
							onpointermove={restOnRecent}
							onpointerleave={unrest}
							onpointerdown={unrest}
						>
							<Clock size={16} class="shrink-0 opacity-80" />Recent
						</button>
						{#if web}
							{@render pageRow('gallery', 'Gallery', Images)}
							{@render pageRow('library', 'Library', Layers)}
						{/if}
					{/if}
					{#each places as place (place.path)}
						{@render folderRow('place', place, place.icon)}
					{/each}
				</div>
			{/if}
		</div>
	{/if}

	{@render devices?.(navItemClass, handleNavigate)}

	{#if onPlace && web}
		<div class="border-b border-border-secondary py-1.5">
			{@render pageRow('shared-with-me', 'Shared with me', Users)}
			{@render pageRow('trash', 'Trash', Trash2)}
		</div>
	{/if}

	<!-- Favorites Section: a folder dropped here, not on a favorite, is pinned. -->
	<div
		class="border-b border-border-secondary {pinning
			? 'bg-accent/10 ring-1 ring-accent ring-inset'
			: ''}"
		role="region"
		aria-label="Favorites"
		ondragover={(event) => {
			if (draggedFolders().length === 0) return;
			event.preventDefault();
			// Drags allow copy or move; pinning copies nothing, but must use one of them.
			if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy';
			pinning = true;
		}}
		ondragleave={(event) => {
			const area = event.currentTarget;
			if (event.relatedTarget instanceof Node && area.contains(event.relatedTarget)) return;
			pinning = false;
		}}
		ondrop={(event) => {
			pinning = false;
			const folders = draggedFolders();
			if (folders.length === 0) return;
			event.preventDefault();
			for (const folder of folders)
				if (!roots.some((root) => root.name === folder.path))
					settingsStore.pinFavoriteFolder(folder);
		}}
	>
		{@render heading(
			'Favorites',
			favoritesCollapsed,
			() => (favoritesCollapsed = !favoritesCollapsed)
		)}
		{#if !favoritesCollapsed}
			<div class="pb-2">
				{#if favorites.length === 0}
					<div class="px-5 py-2 text-xs text-text-muted">No favorites yet</div>
				{:else}
					{#each favorites as fav (fav.path)}
						<div class="group relative">
							{@render folderRow('favorite', fav, Star)}
							<button
								type="button"
								class="absolute top-1 right-2 flex h-6 w-6 items-center justify-center rounded border-none bg-transparent text-text-muted opacity-0 transition-opacity group-hover:opacity-100 hover:bg-surface-secondary hover:text-text-primary"
								onclick={(event) => handleUnpin(fav.path, event)}
								title="Unpin"
								aria-label="Unpin {fav.name}"
							>
								<X size={14} />
							</button>
						</div>
					{/each}
				{/if}
			</div>
		{/if}
	</div>
</aside>
