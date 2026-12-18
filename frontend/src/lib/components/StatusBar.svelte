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
		onViewModeChange?: (mode: ViewMode) => void;
	}

	let {
		itemCount = 0,
		selectedCount = 0,
		selectedBytes = 0,
		viewMode = 'list',
		onViewModeChange
	}: Props = $props();

	const statusText = $derived.by(() => {
		if (selectedCount > 0) {
			const size = selectedBytes > 0 ? ` · ${formatFileSize(selectedBytes)}` : '';
			return `${selectedCount} of ${itemCount} selected${size}`;
		}

		return `${itemCount} item${itemCount !== 1 ? 's' : ''}`;
	});

	const viewButtonClass =
		'flex h-5.5 w-5.5 pointer-coarse:h-8 pointer-coarse:w-8 cursor-pointer items-center justify-center rounded-sm border-none bg-transparent text-text-muted transition-all duration-100 hover:text-text-secondary';
	const activeViewButtonClass = 'bg-surface-elevated text-text-primary';
</script>

<footer
	class="browse-chrome flex items-center justify-between border-t border-border-secondary bg-surface-primary px-3 py-1 text-xs text-text-secondary"
>
	<span role="status" aria-live="polite" aria-atomic="true">{statusText}</span>
	<div class="flex items-center gap-3">
		<div class="flex gap-0.5 rounded bg-surface-secondary p-0.5">
			<button
				type="button"
				class="{viewButtonClass} {viewMode === 'list' ? activeViewButtonClass : ''}"
				onclick={() => onViewModeChange?.('list')}
				title="List view"
				aria-label="List view"
				aria-pressed={viewMode === 'list'}
			>
				<List size={14} />
			</button>
			<button
				type="button"
				class="{viewButtonClass} {viewMode === 'grid' ? activeViewButtonClass : ''}"
				onclick={() => onViewModeChange?.('grid')}
				title="Grid view"
				aria-label="Grid view"
				aria-pressed={viewMode === 'grid'}
			>
				<LayoutGrid size={14} />
			</button>
		</div>
	</div>
</footer>
