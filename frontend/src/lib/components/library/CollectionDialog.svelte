<script lang="ts">
	/** Adds items to a collection: one the account has, or a new one named here. */
	import { untrack } from 'svelte';
	import { Layers } from 'lucide-svelte';
	import type { FileInfo } from '#lib/api/files.js';
	import { addItems, createWith } from '#lib/library/collect.js';
	import { savedViews } from '#lib/library/saved.svelte.js';
	import { Button, Input, Modal, Spinner } from '#lib/components/ui/index.js';

	let {
		items,
		mode,
		onclose
	}: {
		items: FileInfo[];
		/** `new` asks only for a name, as the menu's New collection does. */
		mode: 'pick' | 'new';
		onclose: () => void;
	} = $props();

	savedViews.ensure();
	let name = $state('');
	let busy = $state(false);
	let problem = $state<string | null>(null);
	const picking = untrack(() => mode) === 'pick';
	const count = $derived(
		items.length === 1 ? '1 item' : `${items.length.toLocaleString('en-US')} items`
	);

	async function create() {
		const trimmed = name.trim();
		if (!trimmed) {
			problem = 'Enter a name.';
			return;
		}
		busy = true;
		const made = await createWith(trimmed, items);
		busy = false;
		if (made) onclose();
	}

	async function add(id: string) {
		busy = true;
		const added = await addItems(id, items);
		busy = false;
		if (added) onclose();
	}
</script>

<Modal open title={`Add ${count} to a collection`} {onclose}>
	<div class="flex flex-col gap-3 text-[13px]">
		{#if picking}
			{#if savedViews.loaded.kind === 'loading' && savedViews.collections.length === 0}
				<div class="flex justify-center py-3"><Spinner /></div>
			{:else if savedViews.collections.length > 0}
				<div
					class="flex max-h-64 flex-col divide-y divide-border-secondary overflow-y-auto rounded-xl bg-surface-primary"
				>
					{#each savedViews.collections as collection (collection.id)}
						<button
							type="button"
							class="flex cursor-pointer items-center gap-2.5 px-3 py-2.5 text-left hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none disabled:cursor-not-allowed"
							disabled={busy}
							onclick={() => void add(collection.id)}
						>
							<Layers size={16} class="shrink-0 text-text-secondary" />
							<span class="min-w-0 flex-1 truncate text-text-primary">{collection.name}</span>
							<span class="shrink-0 text-xs text-text-muted tabular-nums">
								{collection.count.toLocaleString('en-US')}
							</span>
						</button>
					{/each}
				</div>
			{/if}
		{/if}
		<form
			class="flex items-center gap-2"
			onsubmit={(event) => {
				event.preventDefault();
				void create();
			}}
		>
			<div class="min-w-0 flex-1">
				<Input bind:value={name} placeholder="New collection" />
			</div>
			<Button variant="primary" size="sm" type="submit" disabled={busy}>Create</Button>
		</form>
		{#if problem}<p class="m-0 text-xs text-danger" role="alert">{problem}</p>{/if}
	</div>
</Modal>
