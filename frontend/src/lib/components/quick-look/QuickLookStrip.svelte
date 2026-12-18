<script lang="ts">
	import type { FileInfo } from '#lib/api/files.js';
	import FileThumbnail from '#lib/components/FileThumbnail.svelte';
	import { STRIP_HEIGHT, stripLayout } from '#lib/quickLook/strip.js';

	let {
		items,
		current,
		width,
		onselect
	}: {
		items: FileInfo[];
		current: number;
		width: number;
		onselect: (item: FileInfo) => void;
	} = $props();

	const layout = $derived(stripLayout(items.length, current, width));
</script>

{#if layout}
	<div class="flex w-full shrink-0 justify-center" style:height="{STRIP_HEIGHT}px">
		<div
			class="h-full rounded-xl border border-white/7 bg-black/28 p-1.5"
			style:width="{layout.dock}px"
		>
			<div class="relative size-full overflow-hidden">
				{#each layout.tiles as tile (items[tile.index].path)}
					{@const item = items[tile.index]}
					<!-- A tile faded out past the dock's edge is out of the Tab order and the tree. -->
					<button
						type="button"
						title={item.name}
						aria-label={item.name}
						aria-current={tile.selected || undefined}
						tabindex={tile.opacity > 0 ? undefined : -1}
						aria-hidden={tile.opacity > 0 ? undefined : true}
						class={[
							'absolute cursor-pointer rounded-lg border-none p-0 transition-[left,top,width,height,opacity] duration-[240ms] ease-out',
							tile.selected ? 'bg-white/95 p-0.5 shadow-md' : 'bg-transparent hover:!opacity-90'
						]}
						style:left="{tile.left}px"
						style:top="{tile.top}px"
						style:width="{tile.size}px"
						style:height="{tile.size}px"
						style:opacity={tile.opacity}
						onclick={() => onselect(item)}
					>
						<span class="flex size-full overflow-hidden rounded-md bg-[#2a2a2e]">
							<FileThumbnail file={item} width={96} height={96} fit="cover" alt="" />
						</span>
					</button>
				{/each}
			</div>
		</div>
	</div>
{/if}
