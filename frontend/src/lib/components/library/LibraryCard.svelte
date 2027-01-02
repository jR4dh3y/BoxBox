<script lang="ts">
	/**
	 * A smart folder or collection on the Library page: a cover of its first four items, its name
	 * and how many items it holds, shaped like a drive card on Overview.
	 */
	import { Ellipsis } from 'lucide-svelte';
	import type { CatalogItem } from '#lib/api/catalogItem.js';
	import { getThumbnailUrl } from '#lib/api/files.js';
	import { getFileIcon } from '#lib/utils/fileTypes.js';

	let {
		name,
		count,
		cover,
		onopen,
		onmenu
	}: {
		name: string;
		count: number;
		cover: readonly CatalogItem[];
		onopen: () => void;
		/** Its menu, at the pointer or under its button. */
		onmenu: (x: number, y: number) => void;
	} = $props();

	const cells = $derived(Array.from({ length: 4 }, (_, index) => cover[index]));
	const items = $derived(count === 1 ? '1 item' : `${count.toLocaleString('en-US')} items`);
</script>

<div class="group/card relative">
	<button
		type="button"
		class="flex w-full cursor-pointer flex-col overflow-hidden rounded-lg border border-border-primary bg-surface-secondary text-left transition-colors duration-150 hover:border-border-focus hover:bg-surface-tertiary focus-visible:outline-2 focus-visible:outline-accent"
		onclick={onopen}
		oncontextmenu={(event) => {
			event.preventDefault();
			onmenu(event.clientX, event.clientY);
		}}
	>
		<span class="grid aspect-square w-full grid-cols-2 grid-rows-2 gap-px" aria-hidden="true">
			{#each cells as item, index (index)}
				{#if item && (item.kind === 'image' || item.kind === 'video')}
					<img
						src={getThumbnailUrl(item.path, 512, 512, item.modTime)}
						alt=""
						loading="lazy"
						decoding="async"
						class="h-full w-full bg-surface-tertiary object-cover"
					/>
				{:else if item}
					{@const Icon = getFileIcon(item.name, item.isDir)}
					<span class="flex items-center justify-center bg-surface-tertiary text-text-muted">
						<Icon size={22} strokeWidth={1.6} />
					</span>
				{:else}
					<span class="bg-surface-tertiary"></span>
				{/if}
			{/each}
		</span>
		<span class="flex min-w-0 flex-col gap-0.5 px-3 py-2.5">
			<span class="truncate text-[13px] font-medium text-text-primary" title={name}>{name}</span>
			<span class="text-xs text-text-muted">{items}</span>
		</span>
	</button>
	<!-- A finger has no right click, so the card's menu has its own button on touch screens. -->
	<button
		type="button"
		class="absolute right-1 bottom-1.5 hidden h-8 w-8 items-center justify-center rounded text-text-secondary active:bg-surface-elevated pointer-coarse:flex"
		aria-label={`More for ${name}`}
		aria-haspopup="menu"
		onclick={(event) => {
			const bounds = event.currentTarget.getBoundingClientRect();
			onmenu(bounds.left, bounds.bottom + 4);
		}}
	>
		<Ellipsis size={16} />
	</button>
</div>
