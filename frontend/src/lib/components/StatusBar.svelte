<script lang="ts">
	/**
	 * StatusBar component - bottom status bar with item count and view options
	 */
	import { List, LayoutGrid } from 'lucide-svelte';
	import type { ViewMode } from '#lib/types/files.js';
	import { formatFileSize } from '#lib/utils/format.js';

	interface Props {
		itemCount?: number;
		selectedCount?: number;
		/** Combined size of the selected files; 0 when only folders are selected. */
		selectedBytes?: number;
		viewMode?: ViewMode;
		/** Without it the page has one view, and the bar no switch. */
		onViewModeChange?: (mode: ViewMode) => void;
		/** What is counted: items, or a search's results. */
		noun?: 'item' | 'result';
		/** Indexed folders a search covers that are still being scanned. */
		indexing?: readonly string[];
	}

	let {
		itemCount = 0,
		selectedCount = 0,
		selectedBytes = 0,
		viewMode = 'list',
		onViewModeChange,
		noun = 'item',
		indexing = []
	}: Props = $props();
	const still = $derived(indexing.map((path) => path.split('/').at(-1)).join(', '));

	const statusText = $derived.by(() => {
		const total = itemCount.toLocaleString('en-US');
		if (selectedCount > 0) {
			const size = selectedBytes > 0 ? ` · ${formatFileSize(selectedBytes)}` : '';
			return `${selectedCount.toLocaleString('en-US')} of ${total} selected${size}`;
		}

		return `${total} ${noun}${itemCount !== 1 ? 's' : ''}`;
	});
</script>

<footer
	class="browse-chrome flex items-center justify-between border-t border-border-secondary bg-surface-primary px-3 py-1 text-xs text-text-secondary"
>
	<span role="status" aria-live="polite" aria-atomic="true">{statusText}</span>
	<!-- The bar keeps its height where a page has no view to switch. -->
	<div class="flex h-[26px] items-center pointer-coarse:h-9">
		{#if still}
			<span class="truncate">Still indexing {still}</span>
		{:else if onViewModeChange}
			<div class="flex gap-0.5 rounded bg-surface-secondary p-0.5">
				<button
					type="button"
					class="view-button"
					onclick={() => onViewModeChange('list')}
					title="List view"
					aria-label="List view"
					aria-pressed={viewMode === 'list'}
				>
					<List size={14} />
				</button>
				<button
					type="button"
					class="view-button"
					onclick={() => onViewModeChange('grid')}
					title="Grid view"
					aria-label="Grid view"
					aria-pressed={viewMode === 'grid'}
				>
					<LayoutGrid size={14} />
				</button>
			</div>
		{/if}
	</div>
</footer>
