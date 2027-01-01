<script module lang="ts">
	import type { BrowseLocation } from '#lib/browse/location.svelte.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import type { FileInfo } from '#lib/api/files.js';
	import { shelfStore } from '#lib/stores/shelf.svelte.js';
	import LoadError from './LoadError.svelte';

	export { button, tray };
</script>

{#snippet button()}
	{#if shelfStore.count > 0}
		<button
			type="button"
			class="flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded border border-border-primary bg-surface-secondary px-2 text-xs font-medium text-text-primary hover:bg-surface-elevated"
			aria-label="File shelf"
			aria-expanded={shelfStore.open}
			title={shelfStore.open ? 'Hide shelf' : 'Show shelf'}
			onclick={() => shelfStore.toggle()}
		>
			<span>Shelf ({shelfStore.count})</span>
		</button>
	{/if}
{/snippet}

{#snippet tray(
	location: BrowseLocation,
	data: BrowseData,
	overlayOpen: boolean,
	onShareItem?: (file: FileInfo) => void
)}
	{#if !overlayOpen && shelfStore.open}
		{#await import('./FileShelfTray.svelte') then { default: FileShelfTray }}
			<FileShelfTray
				currentFolder={location.place.kind === 'folder' ? location.path : ''}
				currentReadOnly={data.isReadOnly}
				{onShareItem}
			/>
		{:catch}
			<LoadError label="file shelf" onClose={() => (shelfStore.open = false)} />
		{/await}
	{/if}
{/snippet}
