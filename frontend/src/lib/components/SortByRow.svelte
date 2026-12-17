<script lang="ts">
	/** The one-column list's header: what it is sorted by, and a menu to change it. */
	import { Check, ChevronDown, ChevronUp } from 'lucide-svelte';
	import ContextMenu from './ui/ContextMenu.svelte';
	import { columnLabel, type Column } from '#lib/browse/columns.js';
	import type { SortDir } from '#lib/types/files.js';

	let {
		height,
		thClass,
		sortedBy,
		sortDir,
		sortable,
		onSort
	}: {
		height: number;
		thClass: string;
		sortedBy: Column | null;
		sortDir: SortDir;
		sortable: readonly Column[];
		onSort?: (column: Column) => void;
	} = $props();

	let menu = $state<{ x: number; y: number } | null>(null);
	const items = $derived(
		sortable.map((column) => ({
			id: column,
			label: columnLabel(column),
			icon: sortedBy === column ? Check : undefined
		}))
	);
</script>

<tr aria-rowindex="1" style="height: {height}px">
	<th class="{thClass} px-0" role="columnheader" data-file-header="true">
		<button
			type="button"
			class="flex h-full w-full items-center gap-1 px-3 text-left font-medium text-text-secondary"
			aria-haspopup="menu"
			aria-expanded={menu !== null}
			onclick={(event) => {
				const bounds = event.currentTarget.getBoundingClientRect();
				menu = { x: bounds.left + 8, y: bounds.bottom };
			}}
		>
			<span>Sort by {columnLabel(sortedBy ?? 'name').toLowerCase()}</span>
			{#if sortDir === 'asc'}<ChevronUp size={12} />{:else}<ChevronDown size={12} />{/if}
		</button>
	</th>
</tr>

{#if menu}
	<!-- The menu sits inside the list's table, whose keys would open or pick the active file. -->
	<!-- Escape still reaches the window, where the menu closes on it. -->
	<!-- svelte-ignore a11y_no_static_element_interactions -->
	<div
		class="contents"
		onkeydown={(event) => {
			if (event.key !== 'Escape') event.stopPropagation();
		}}
	>
		<ContextMenu
			{items}
			x={menu.x}
			y={menu.y}
			onSelect={(id) => {
				const column = sortable.find((candidate) => candidate === id);
				if (column) onSort?.(column);
			}}
			onClose={() => (menu = null)}
		/>
	</div>
{/if}
