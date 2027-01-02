<script lang="ts">
	/**
	 * One result as a line: its icon, its name with the searched words marked, the folder it is
	 * in, and under them the passage that matched.
	 */
	import type { CatalogItem } from '#lib/api/catalogItem.js';
	import type { SearchMatch } from '#lib/api/search.js';
	import type { RenameEditor } from '#lib/browse/renameEditor.js';
	import { highlight, passagePrefix } from '#lib/search/results.js';
	import { getFileIcon } from '#lib/utils/fileTypes.js';

	let {
		item,
		match,
		query,
		folder,
		selected,
		active,
		renameEditor
	}: {
		item: CatalogItem;
		match: SearchMatch | undefined;
		/** The words searched for, which the name marks. */
		query: string;
		/** Where it is, as the page names folders; empty for the folder searched. */
		folder: string;
		selected: boolean;
		active: boolean;
		renameEditor: RenameEditor | null;
	} = $props();

	const Icon = $derived(getFileIcon(item.name, item.kind === 'folder'));
	const passage = $derived(match && match.kind !== 'name' ? match.snippet : []);
	const mark = 'rounded-[2px] bg-search-match/20 px-px text-search-match';
</script>

<div
	class="flex h-full items-start gap-2.5 border-b border-border-secondary px-3 pt-2 text-[13px] {selected
		? 'bg-selection'
		: active
			? 'bg-surface-secondary'
			: 'hover:bg-surface-secondary'}"
>
	<Icon
		size={16}
		class="mt-0.5 shrink-0 {item.kind === 'folder' ? 'text-folder' : 'text-text-secondary'}"
	/>
	<div class="min-w-0 flex-1">
		{#if renameEditor?.path === item.path}
			{#await import('../InlineNameEditor.svelte') then { default: InlineNameEditor }}
				<InlineNameEditor
					value={renameEditor.name}
					isDir={renameEditor.isDir}
					problem={renameEditor.problem}
					oninput={renameEditor.oninput}
					oncommit={renameEditor.oncommit}
					oncancel={renameEditor.oncancel}
				/>
			{/await}
		{:else}
			<div class="truncate text-text-primary" title={item.name}>
				{#each highlight(item.name, query) as part, index (index)}<span
						class={part.match ? mark : ''}
					>
						{part.text}
					</span>{/each}
				{#if folder}<span class="ml-2 text-xs text-text-muted">{folder}</span>{/if}
			</div>
		{/if}
		{#if passage.length > 0}
			<div class="truncate text-xs text-text-secondary">
				{passagePrefix(match)}{#each passage as part, index (index)}<span
						class={part.match ? mark : ''}
					>
						{part.text}
					</span>{/each}
			</div>
		{/if}
	</div>
</div>
