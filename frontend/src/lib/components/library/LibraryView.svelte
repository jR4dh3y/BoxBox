<script lang="ts">
	/**
	 * The Library: the account's smart folders and collections as cards, like the drives on
	 * Overview. A card opens its page; its menu renames, edits or deletes it.
	 */
	import { onMount, untrack } from 'svelte';
	import { Pencil, Plus, Trash2 } from 'lucide-svelte';
	import type { CatalogItem } from '#lib/api/catalogItem.js';
	import type { BrowsePlace } from '#lib/browse/browsePlace.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import { catalogLive } from '#lib/library/catalogLive.svelte.js';
	import type { SavedViewDialog } from '#lib/library/dialogs.js';
	import { savedViews } from '#lib/library/saved.svelte.js';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { CONFIG } from '#lib/config.js';
	import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';
	import ContextMenu from '../ui/ContextMenu.svelte';
	import LibraryCard from './LibraryCard.svelte';
	import SavedViewDialogs from './SavedViewDialogs.svelte';

	let {
		data,
		onPlace
	}: {
		data: BrowseData;
		onPlace: (to: Exclude<BrowsePlace, { kind: 'folder' }>) => void;
	} = $props();

	// Counts and covers follow the files, so the cards read again when indexed files change.
	onMount(() => void savedViews.refresh());
	let seen = catalogLive.files;
	$effect(() => {
		const files = catalogLive.files;
		untrack(() => {
			if (files === seen) return;
			seen = files;
			void savedViews.refresh();
		});
	});
	$effect(() => {
		const loaded = savedViews.loaded;
		data.setPlaceView({
			title: 'Library',
			items: [],
			count: savedViews.smartFolders.length + savedViews.collections.length,
			loading: loaded.kind === 'idle' || loaded.kind === 'loading',
			error: loaded.kind === 'failed' ? loaded.message : null,
			empty: ''
		});
	});
	$effect(() => () => data.setPlaceView(null));

	type Target = { kind: 'collection' | 'smart-folder'; id: string; name: string };
	let menu = $state<{ x: number; y: number; target: Target } | null>(null);
	let dialog = $state<SavedViewDialog | null>(null);
	const menuItems = $derived(
		menu?.target.kind === 'smart-folder'
			? [
					{ id: 'edit', label: 'Edit…', icon: Pencil },
					{ id: 'delete', label: 'Delete smart folder', icon: Trash2 }
				]
			: [
					{ id: 'rename', label: 'Rename…', icon: Pencil },
					{ id: 'delete', label: 'Delete collection', icon: Trash2 }
				]
	);

	function choose(action: string) {
		const target = menu?.target;
		if (!target) return;
		const folder = target.kind === 'smart-folder' ? savedViews.smartFolder(target.id) : undefined;
		if (action === 'delete')
			dialog = { kind: 'delete', target: target.kind, id: target.id, name: target.name };
		else if (action === 'rename')
			dialog = { kind: 'rename-collection', id: target.id, name: target.name };
		else if (action === 'edit' && folder) dialog = { kind: 'edit-smart-folder', folder };
	}

	const loading = $derived(
		(savedViews.loaded.kind === 'idle' || savedViews.loaded.kind === 'loading') &&
			savedViews.smartFolders.length + savedViews.collections.length === 0
	);
	// Cards read before show at once while the server confirms them; a first read waits quietly.
	const spinner = createDelayedFlag(() => loading, CONFIG.ui.spinnerDelayMs);
	interface Section {
		kind: 'collection' | 'smart-folder';
		title: string;
		list: readonly { id: string; name: string; count: number; cover: CatalogItem[] }[];
		empty: string;
	}
	const sections: Section[] = $derived([
		{
			kind: 'smart-folder',
			title: 'Smart folders',
			list: savedViews.smartFolders,
			empty: 'No smart folders yet.'
		},
		{
			kind: 'collection',
			title: 'Collections',
			list: savedViews.collections,
			empty: 'No collections yet.'
		}
	]);
	const grid = 'grid gap-4 [grid-template-columns:repeat(auto-fill,minmax(9.5rem,12.5rem))]';
</script>

<div class="h-full overflow-y-auto p-4 sm:p-6">
	{#if savedViews.loaded.kind === 'failed'}
		<p class="m-0 text-[13px] text-danger" role="alert">{savedViews.loaded.message}</p>
	{:else if loading}
		{#if spinner.value}<div class="flex justify-center py-6"><Spinner /></div>{/if}
	{:else}
		<div class="flex flex-col gap-6">
			{#each sections as section (section.kind)}
				<section class="flex flex-col gap-3" aria-label={section.title}>
					<div class="flex items-center justify-between gap-3">
						<h3 class="m-0 text-[13px] font-semibold text-text-primary">{section.title}</h3>
						<Button
							variant="ghost"
							size="sm"
							onclick={() =>
								(dialog = {
									kind: section.kind === 'collection' ? 'new-collection' : 'new-smart-folder'
								})}
						>
							<Plus size={13} />New
						</Button>
					</div>
					{#if section.list.length === 0}
						<p class="m-0 text-[13px] text-text-muted">{section.empty}</p>
					{:else}
						<div class={grid}>
							{#each section.list as entry, index (entry.id)}
								<!-- The cards arrive one after another, as the drives on Overview do. -->
								<div
									class="motion-safe:animate-rise-in"
									style:animation-delay="{Math.min(index, 8) * 35}ms"
								>
									<LibraryCard
										name={entry.name}
										count={entry.count}
										cover={entry.cover}
										onopen={() => onPlace({ kind: section.kind, id: entry.id })}
										onmenu={(x, y) =>
											(menu = {
												x,
												y,
												target: { kind: section.kind, id: entry.id, name: entry.name }
											})}
									/>
								</div>
							{/each}
						</div>
					{/if}
				</section>
			{/each}
		</div>
	{/if}
</div>

{#if menu}
	<ContextMenu
		items={menuItems}
		x={menu.x}
		y={menu.y}
		onSelect={choose}
		onClose={() => (menu = null)}
	/>
{/if}

{#if dialog}
	<SavedViewDialogs {dialog} onclose={() => (dialog = null)} />
{/if}
