<script lang="ts">
	/**
	 * Toolbar component - navigation buttons, path bar, search, and actions
	 */
	import type { Snippet } from 'svelte';
	import {
		ChevronLeft,
		ChevronRight,
		Inbox,
		PanelLeft,
		PanelRight,
		Plus,
		RefreshCw,
		Settings,
		User
	} from 'lucide-svelte';
	import { shelfStore } from '#lib/stores/shelf.svelte.js';
	import EditablePathBar from '#lib/components/EditablePathBar.svelte';
	import type { DropZone } from '#lib/browse/dropZone.svelte.js';
	import type { Place } from '#lib/browse/placeMenu.js';
	import SearchBar from '#lib/components/SearchBar.svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import type { MountPoint } from '#lib/api/files.js';
	import type { AddAction } from '#lib/utils/addMenu.js';
	import { isLocalDesktop } from '#lib/api/desktop.js';

	interface Props {
		actions?: Snippet;
		refreshDisabled?: boolean;
		/** The Refresh icon turns until everything the refresh started has loaded. */
		refreshing?: boolean;
		pathSegments?: string[];
		pageTitle?: string | null;
		roots?: MountPoint[];
		serverName?: string;
		canGoBack?: boolean;
		canGoForward?: boolean;
		/** Back and Forward walk the browser's history, so a narrow toolbar can leave Forward to it. */
		browserHistory?: boolean;
		onBack?: () => void;
		onForward?: () => void;
		/** Right-click on Back or Forward: the places in that direction. */
		onHistoryMenu?: (back: boolean, x: number, y: number) => void;
		/** Path crumbs and Back take part in drags: crumbs take drops, Back goes back when held. */
		dropTarget?: DropZone;
		onPlaceMenu?: (place: Place, x: number, y: number) => void;
		onNavigate?: (path: string) => void;
		onRefresh?: () => void;
		onSettings?: () => void;
		/** Opens Settings directly to the Account & Profile panel. */
		onProfile?: () => void;
		/** Shows or hides the Details panel; absent where there is none. */
		onToggleDetails?: () => void;
		detailsOpen?: boolean;
		/** Shows the sidebar on windows too narrow to keep it open. */
		onToggleSidebar?: () => void;
		onAdd?: (action: AddAction) => void;
		canCreate?: boolean;
		/** Something is cut or copied, ready to paste here. */
		canPaste?: boolean;
		uploadDisabled?: boolean;
		showSearch?: boolean;
		searchValue?: string;
		searchLoading?: boolean;
		onSearchInput?: (query: string) => void;
		onSearchClear?: () => void;
		includeHiddenSuggestions?: boolean;
	}

	let {
		actions,
		refreshDisabled = false,
		refreshing = false,
		pathSegments = [],
		pageTitle = null,
		roots = [],
		serverName,
		canGoBack = false,
		canGoForward = false,
		browserHistory = false,
		onBack,
		onForward,
		onHistoryMenu,
		dropTarget,
		onPlaceMenu,
		onNavigate,
		onRefresh,
		onSettings,
		onProfile,
		onToggleDetails,
		detailsOpen = false,
		onToggleSidebar,
		onAdd,
		canCreate = false,
		canPaste = false,
		uploadDisabled = false,
		showSearch = false,
		searchValue = '',
		searchLoading = false,
		onSearchInput,
		onSearchClear,
		includeHiddenSuggestions = false
	}: Props = $props();

	let pathBar: EditablePathBar | undefined;
	export function focusLocation() {
		pathBar?.edit();
	}
	let searchBar: SearchBar | undefined = $state();
	export function focusSearch() {
		searchBar?.focus();
	}
	let addMenu = $state<{ x: number; y: number } | null>(null);
	function openAddMenu(event: MouseEvent & { currentTarget: HTMLButtonElement }) {
		const bounds = event.currentTarget.getBoundingClientRect();
		addMenu = { x: bounds.left, y: bounds.bottom + 4 };
	}

	const navBtnClass =
		'w-7 h-7 pointer-coarse:w-9 pointer-coarse:h-9 shrink-0 flex items-center justify-center bg-transparent border-none rounded text-text-secondary cursor-pointer transition-all duration-100 hover:enabled:bg-surface-elevated hover:enabled:text-text-primary active:enabled:opacity-60 disabled:text-text-disabled disabled:cursor-not-allowed';
</script>

<div
	class="browse-chrome @container relative z-50 flex flex-wrap items-center gap-x-2 gap-y-1.5 border-b border-border-secondary bg-surface-primary px-3 py-1.5"
>
	<!-- Navigation buttons -->
	<div class="flex shrink-0 gap-0.5">
		<button
			type="button"
			class="{navBtnClass} md:hidden"
			onclick={onToggleSidebar}
			title="Sidebar"
			aria-label="Show sidebar"
		>
			<PanelLeft size={16} />
		</button>
		<button
			type="button"
			class={navBtnClass}
			disabled={!canGoBack}
			onclick={onBack}
			oncontextmenu={(event) => {
				event.preventDefault();
				onHistoryMenu?.(true, event.clientX, event.clientY);
			}}
			ondragover={() => canGoBack && dropTarget?.hold('back', () => onBack?.())}
			ondragleave={() => dropTarget?.release()}
			title="Back"
		>
			<ChevronLeft size={18} />
		</button>
		<!-- Phones go forward with the browser; the room goes to the path. A pane's history is its own. -->
		<button
			type="button"
			class="{navBtnClass} {browserHistory ? '@max-md:hidden' : ''}"
			disabled={!canGoForward}
			onclick={onForward}
			oncontextmenu={(event) => {
				event.preventDefault();
				onHistoryMenu?.(false, event.clientX, event.clientY);
			}}
			title="Forward"
		>
			<ChevronRight size={18} />
		</button>
	</div>

	<EditablePathBar
		bind:this={pathBar}
		{pageTitle}
		{roots}
		{serverName}
		{pathSegments}
		{onNavigate}
		{dropTarget}
		{onPlaceMenu}
		{includeHiddenSuggestions}
	/>

	{#if showSearch}
		<!-- A narrow toolbar gives search its own row, so the path keeps its room. -->
		<div
			class="order-last w-full @lg:order-none @lg:w-48 @lg:min-w-28 @lg:shrink @3xl:w-64 @5xl:w-96"
		>
			<SearchBar
				bind:this={searchBar}
				value={searchValue}
				onInput={onSearchInput}
				onClear={onSearchClear}
				isLoading={searchLoading}
				placeholder="Search files and folders..."
				compact
			/>
		</div>
	{/if}

	<!-- Action buttons -->
	<div class="flex shrink-0 gap-1">
		{#if actions}
			{@render actions()}
		{:else}
			<!-- On the web, + always offers Add location; a desktop window has none. -->
			<button
				type="button"
				class={navBtnClass}
				disabled={!canCreate && uploadDisabled && isLocalDesktop()}
				onclick={openAddMenu}
				title="New or upload"
				aria-haspopup="menu"
				aria-expanded={addMenu !== null}
			>
				<Plus size={16} />
			</button>
		{/if}
		<button
			type="button"
			class={navBtnClass}
			onclick={onRefresh}
			disabled={refreshDisabled}
			title="Refresh"
			aria-busy={refreshing}
		>
			<RefreshCw size={16} class={refreshing ? 'animate-spin motion-reduce:animate-none' : ''} />
		</button>
		{#if onToggleDetails}
			<button
				type="button"
				class="{navBtnClass} max-md:hidden {detailsOpen
					? 'bg-surface-elevated text-text-primary'
					: ''}"
				onclick={onToggleDetails}
				title="Details (F11)"
				aria-pressed={detailsOpen}
			>
				<PanelRight size={16} />
			</button>
		{/if}
		{#if shelfStore.count > 0}
			<button
				type="button"
				class="flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded border border-border-primary bg-surface-secondary px-2 text-xs font-medium text-text-primary hover:bg-surface-elevated"
				aria-label={`Open file shelf with ${shelfStore.count} items`}
				onclick={() => shelfStore.toggle()}
			>
				<Inbox size={14} />
				<span>Shelf ({shelfStore.count})</span>
			</button>
		{/if}
		{#if onProfile && !isLocalDesktop()}
			<button
				type="button"
				class={navBtnClass}
				onclick={onProfile}
				title="Profile and Account"
				aria-label="Profile and Account"
			>
				<User size={16} />
			</button>
		{/if}
		<button type="button" class={navBtnClass} onclick={onSettings} title="Settings">
			<Settings size={16} />
		</button>
	</div>
</div>

{#if addMenu}
	{#await import('./AddMenu.svelte') then { default: AddMenu }}
		<AddMenu
			x={addMenu.x}
			y={addMenu.y}
			{canCreate}
			canUpload={!uploadDisabled}
			{canPaste}
			onSelect={(action) => onAdd?.(action)}
			onClose={() => (addMenu = null)}
		/>
	{:catch}
		<LoadError label="add menu" onClose={() => (addMenu = null)} />
	{/await}
{/if}
