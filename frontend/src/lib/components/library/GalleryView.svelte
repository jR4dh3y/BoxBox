<script lang="ts">
	/**
	 * The gallery: photos and videos of the indexed folders by the month they were taken, with
	 * the strip, the folder and Save as smart folder above the grid.
	 */
	import { untrack } from 'svelte';
	import { FolderSearch } from 'lucide-svelte';
	import type { useFileActions } from '#lib/browse/fileActions.svelte.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import type { BrowseSelection } from '#lib/browse/selection.svelte.js';
	import { galleryChoice, galleryFor } from '#lib/library/gallery.svelte.js';
	import {
		GALLERY_SHOW,
		galleryEmpty,
		galleryQuery,
		smartFolderName,
		type GalleryShow
	} from '#lib/library/galleryQuery.js';
	import { GalleryScopes } from '#lib/library/galleryScopes.svelte.js';
	import { catalogLive } from '#lib/library/catalogLive.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';
	import { CONFIG } from '#lib/config.js';
	import { Button, Select, Spinner } from '#lib/components/ui/index.js';
	import ChoiceStrip from '../ui/ChoiceStrip.svelte';
	import LoadError from '../LoadError.svelte';
	import GalleryGrid from './GalleryGrid.svelte';

	let {
		data,
		selection,
		files,
		searchText,
		onSettings,
		onSmartFolder
	}: {
		data: BrowseData;
		selection: BrowseSelection;
		files: ReturnType<typeof useFileActions>;
		/** Words from the toolbar's search field; empty shows everything. */
		searchText: string;
		/** Opens Settings at Search, where owners choose folders. */
		onSettings: () => void;
		/** Opens a smart folder that was just saved. */
		onSmartFolder: (id: string) => void;
	} = $props();
	const settings = $derived(settingsStore.current);

	let show = $state<GalleryShow>(galleryChoice.show);
	let scope = $state<string | null>(galleryChoice.scope);
	const filter = $derived({ show, scope, text: searchText });
	const gallery = $derived(galleryFor(galleryQuery(filter)));
	const scopes = new GalleryScopes();
	let barWidth = $state(0);

	$effect(() => {
		galleryChoice.show = show;
		galleryChoice.scope = scope;
	});
	// Read on opening, for each filter, and whenever indexed files change.
	$effect(() => {
		void catalogLive.files;
		const current = gallery;
		untrack(() => void current.refresh());
	});
	$effect(() => {
		void catalogLive.status;
		untrack(() => void scopes.refresh());
	});
	// Refresh, and changes made in BoxBox, read it again too.
	$effect(() =>
		browseRequests.onChange((event) =>
			event === 'changed' ? Promise.all([gallery.refresh(), scopes.refresh()]) : undefined
		)
	);
	$effect(() => {
		const current = gallery;
		data.setPlaceView({
			title: 'Gallery',
			items: current.items,
			count: current.total,
			loading: current.timeline.kind === 'loading',
			error: current.timeline.kind === 'failed' ? current.timeline.message : null,
			empty: ''
		});
	});
	$effect(() => () => data.setPlaceView(null));

	const loading = $derived(gallery.timeline.kind === 'loading');
	const spinner = createDelayedFlag(() => loading, CONFIG.ui.spinnerDelayMs);
	// An empty gallery waits for the folder list, which says why it is empty.
	const empty = $derived(
		gallery.timeline.kind === 'ready' && gallery.total === 0 && scopes.folders !== null
			? galleryEmpty(filter, scopes.folders)
			: null
	);
	const scopeOptions = $derived([
		{ value: '', label: barWidth > 0 && barWidth < 420 ? 'All folders' : 'All indexed folders' },
		...(scopes.folders ?? []).map((folder) => ({ value: folder.path, label: folder.name }))
	]);

	let saving = $state<{ name: string } | null>(null);
	function save() {
		const named = scopes.folders?.find((folder) => folder.path === scope)?.name ?? null;
		saving = { name: smartFolderName(filter, named) };
	}
</script>

<div class="flex h-full min-h-0 flex-col bg-surface-primary">
	{#if empty?.kind !== 'no-folders'}
		<div
			class="flex flex-wrap items-center gap-2 px-3 pt-2.5 pb-1.5 max-sm:px-2"
			bind:clientWidth={barWidth}
		>
			<!-- The strip's buttons are drawn as tall as the select and the button beside it. -->
			<div class="w-full sm:w-60 [&_button]:min-h-7">
				<ChoiceStrip
					label="Show"
					options={GALLERY_SHOW}
					value={show}
					onchange={(value) => (show = value)}
				/>
			</div>
			<div class="min-w-0 flex-1 sm:w-52 sm:flex-none">
				<Select
					label="Folder"
					value={scope ?? ''}
					options={scopeOptions}
					onchange={(value) => (scope = value || null)}
				/>
			</div>
			<span class="hidden flex-1 sm:block"></span>
			<Button variant="secondary" disabled={loading} onclick={save}>
				<FolderSearch size={15} />Save as smart folder
			</Button>
		</div>
	{/if}

	{#if gallery.timeline.kind === 'failed'}
		<div role="alert" class="flex flex-1 items-center justify-center gap-3 p-6 text-[13px]">
			<span>{gallery.timeline.message}</span>
			<Button variant="secondary" size="sm" onclick={() => void gallery.refresh()}>Retry</Button>
		</div>
	{:else if empty}
		<div
			class="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center text-[13px] text-text-secondary"
		>
			{#if empty.kind === 'no-folders' && accountStore.isOwner}
				<p class="m-0">No folders are indexed yet.</p>
				<Button variant="primary" size="sm" onclick={onSettings}>Choose folders</Button>
			{:else if empty.kind === 'no-folders'}
				<p class="m-0">None of the folders you can open are indexed yet.</p>
			{:else if empty.kind === 'indexing'}
				<p class="m-0">Indexing your folders. Photos and videos appear here as they are found.</p>
			{:else}
				<p class="m-0">{empty.message}</p>
			{/if}
		</div>
	{:else}
		<div class="relative flex min-h-0 flex-1">
			{#if spinner.value}
				<div class="absolute inset-0 z-10 flex items-center justify-center"><Spinner /></div>
			{/if}
			<GalleryGrid
				{gallery}
				selectedPaths={selection.paths}
				zoom={settings.gridZoom}
				selectionCheckboxes={settings.selectionCheckboxes}
				previewOnSingleClick={settings.previewOnSingleClick}
				onSelectionChange={selection.set}
				onOpen={files.openFile}
				onAction={files.handleContextMenuAction}
			/>
		</div>
	{/if}
</div>

{#if saving}
	{@const query = galleryQuery(filter)}
	{#await import('./SmartFolderDialog.svelte') then { default: SmartFolderDialog }}
		<SmartFolderDialog
			mode={{ kind: 'create', name: saving.name, query }}
			onclose={() => (saving = null)}
			onsaved={(folder) => {
				saving = null;
				onSmartFolder(folder.id);
			}}
		/>
	{:catch}
		<LoadError label="smart folder dialog" onClose={() => (saving = null)} />
	{/await}
{/if}
