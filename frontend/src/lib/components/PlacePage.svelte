<script lang="ts">
	/**
	 * A page that is no listing: the gallery, the library, Shared with me or this server's Trash. They load
	 * together, in one download, when the first of them opens.
	 */
	import type { BrowsePlace } from '#lib/browse/browsePlace.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import type { useFileActions } from '#lib/browse/fileActions.svelte.js';
	import type { BrowseLocation } from '#lib/browse/location.svelte.js';
	import type { BrowseSelection } from '#lib/browse/selection.svelte.js';
	import GalleryView from './library/GalleryView.svelte';
	import LibraryView from './library/LibraryView.svelte';
	import ServerTrashView from './ServerTrashView.svelte';
	import SharedWithMeView from './SharedWithMeView.svelte';

	let {
		page,
		data,
		selection,
		files,
		location,
		onSettings,
		onPlace
	}: {
		page: 'gallery' | 'library' | 'shared-with-me' | 'trash';
		data: BrowseData;
		selection: BrowseSelection;
		files: ReturnType<typeof useFileActions>;
		location: BrowseLocation;
		/** Opens Settings at Search. */
		onSettings: () => void;
		onPlace: (to: Exclude<BrowsePlace, { kind: 'folder' }>) => void;
	} = $props();
</script>

{#if page === 'gallery'}
	<GalleryView
		{data}
		{selection}
		{files}
		searchText={location.isSearchActive ? location.trimmedSearchQuery : ''}
		{onSettings}
		onSmartFolder={(id) => onPlace({ kind: 'smart-folder', id })}
	/>
{:else if page === 'library'}
	<LibraryView {data} {onPlace} />
{:else if page === 'shared-with-me'}
	<SharedWithMeView onOpenFolder={(path) => location.navigate(path)} />
{:else}
	<ServerTrashView />
{/if}
