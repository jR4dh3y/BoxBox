<script lang="ts">
	/**
	 * A photo or video as a square tile, for the gallery, search results and saved views: the
	 * prepared thumbnail, a video's glyph and length, and the selection's ring. The tile around it
	 * places it and takes the pointer.
	 */
	import { Video } from 'lucide-svelte';
	import type { CatalogItem } from '#lib/api/catalogItem.js';
	import { getThumbnailUrl } from '#lib/api/files.js';
	import { duration } from '#lib/library/months.js';
	import { getFileIcon } from '#lib/utils/fileTypes.js';

	let {
		item,
		selected,
		active,
		size
	}: {
		item: CatalogItem;
		selected: boolean;
		/** Under the keyboard cursor. */
		active: boolean;
		/** Drawn width in pixels, for the icon of a file without a picture. */
		size: number;
	} = $props();

	let broken = $state(false);
	const Icon = $derived(getFileIcon(item.name, item.isDir));
	const pictured = $derived(!broken && (item.kind === 'image' || item.kind === 'video'));
</script>

{#if pictured}
	<!-- The catalog prepares 512 pixel squares ahead of time; the tile crops to fit. -->
	<img
		src={getThumbnailUrl(item.path, 512, 512, item.modTime)}
		alt=""
		loading="lazy"
		decoding="async"
		draggable="false"
		class="h-full w-full object-cover"
		onerror={() => (broken = true)}
	/>
{:else}
	<span class="flex h-full w-full items-center justify-center text-text-muted">
		<Icon size={Math.min(40, Math.max(16, size / 3))} strokeWidth={1.6} />
	</span>
{/if}
{#if item.kind === 'video'}
	<span
		class="pointer-events-none absolute inset-x-1 bottom-0.5 flex items-center justify-between text-[11px] text-white [text-shadow:0_1px_2px_rgb(0_0_0/0.8)]"
	>
		<Video size={13} />
		{#if item.durationMs}<span class="tabular-nums">{duration(item.durationMs)}</span>{/if}
	</span>
{/if}
{#if selected}
	<span class="pointer-events-none absolute inset-0 rounded-[2px] ring-2 ring-accent ring-inset"
	></span>
{:else if active}
	<span class="pointer-events-none absolute inset-0 rounded-[2px] ring-1 ring-text-muted ring-inset"
	></span>
{/if}
