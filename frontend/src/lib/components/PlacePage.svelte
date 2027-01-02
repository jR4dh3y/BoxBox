<script lang="ts">
	/**
	 * A page that is not a folder listing: the gallery, the library, Shared with me, this server's
	 * Trash, search results, a collection or a smart folder. Each view loads on demand.
	 */
	import type { CatalogItem } from '#lib/api/catalogItem.js';
	import type { BrowsePlace } from '#lib/browse/browsePlace.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import type { useFileActions } from '#lib/browse/fileActions.svelte.js';
	import type { BrowseLocation } from '#lib/browse/location.svelte.js';
	import type { RenameEditor } from '#lib/browse/renameEditor.js';
	import type { BrowseSelection } from '#lib/browse/selection.svelte.js';
	import type { ItemsSource } from '#lib/library/listPage.svelte.js';
	import LoadError from './LoadError.svelte';

	export type PlaceTarget =
		{ kind: 'gallery' | 'library' | 'shared-with-me' | 'trash' } | ItemsSource;

	let {
		target,
		data,
		selection,
		files,
		location,
		renameEditor,
		onSettings,
		onPlace,
		onVisibleItems
	}: {
		target: PlaceTarget;
		data: BrowseData;
		selection: BrowseSelection;
		files: ReturnType<typeof useFileActions>;
		location: BrowseLocation;
		renameEditor: RenameEditor | null;
		/** Opens Settings at Search. */
		onSettings: () => void;
		onPlace: (to: Exclude<BrowsePlace, { kind: 'folder' }>) => void;
		onVisibleItems?: (items: readonly CatalogItem[] | null) => void;
	} = $props();

	const source: ItemsSource | null = $derived(
		target.kind === 'search' || target.kind === 'collection' || target.kind === 'smart-folder'
			? target
			: null
	);
</script>

{#if target.kind === 'gallery'}
	{#await import('./library/GalleryView.svelte') then { default: GalleryView }}
		<GalleryView
			{data}
			{selection}
			{files}
			searchText={location.isSearchActive ? location.trimmedSearchQuery : ''}
			{onSettings}
			onSmartFolder={(id) => onPlace({ kind: 'smart-folder', id })}
		/>
	{:catch}
		<LoadError label="page" inline />
	{/await}
{:else if target.kind === 'library'}
	{#await import('./library/LibraryView.svelte') then { default: LibraryView }}
		<LibraryView {data} {onPlace} />
	{:catch}
		<LoadError label="page" inline />
	{/await}
{:else if target.kind === 'shared-with-me'}
	{#await import('./SharedWithMeView.svelte') then { default: SharedWithMeView }}
		<SharedWithMeView onOpenFolder={(path) => location.navigate(path)} />
	{:catch}
		<LoadError label="page" inline />
	{/await}
{:else if target.kind === 'trash'}
	{#await import('./ServerTrashView.svelte') then { default: ServerTrashView }}
		<ServerTrashView />
	{:catch}
		<LoadError label="page" inline />
	{/await}
{:else if source}
	{#key 'id' in source ? source.id : source.kind}
		{#await import('./library/ItemsPage.svelte') then { default: ItemsPage }}
			<ItemsPage {source} {data} {selection} {files} {location} {renameEditor} {onVisibleItems} />
		{:catch}
			<LoadError label="page" inline />
		{/await}
	{/key}
{/if}
