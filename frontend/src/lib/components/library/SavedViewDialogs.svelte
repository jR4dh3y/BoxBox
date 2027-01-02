<script lang="ts">
	/**
	 * Naming and deleting what the Library holds: a new or renamed collection, a new or edited
	 * smart folder, or either one deleted. The files themselves stay where they are.
	 */
	import { untrack } from 'svelte';
	import {
		createCollection,
		deleteCollection,
		deleteSmartFolder,
		renameCollection
	} from '#lib/api/library.js';
	import type { SavedViewDialog } from '#lib/library/dialogs.js';
	import { savedViews } from '#lib/library/saved.svelte.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { Button, Input, Modal } from '#lib/components/ui/index.js';
	import SmartFolderDialog from './SmartFolderDialog.svelte';

	let { dialog, onclose }: { dialog: SavedViewDialog; onclose: () => void } = $props();

	const start = untrack(() => dialog);
	let name = $state(start.kind === 'rename-collection' ? start.name : '');
	let problem = $state<string | null>(null);
	let busy = $state(false);

	async function run(work: () => Promise<void>, fallback: string) {
		if (busy) return;
		busy = true;
		problem = null;
		try {
			await work();
			savedViews.edited();
			onclose();
		} catch (error) {
			problem = error instanceof Error ? error.message : fallback;
		} finally {
			busy = false;
		}
	}

	function saveName() {
		const trimmed = name.trim();
		if (!trimmed) {
			problem = 'Enter a name.';
			return;
		}
		const current = dialog;
		if (current.kind === 'new-collection')
			void run(async () => {
				await createCollection(trimmed, []);
			}, 'The collection could not be made.');
		else if (current.kind === 'rename-collection')
			void run(() => renameCollection(current.id, trimmed), 'The collection could not be renamed.');
	}

	function remove() {
		const current = dialog;
		if (current.kind !== 'delete') return;
		void run(async () => {
			await (current.target === 'collection'
				? deleteCollection(current.id)
				: deleteSmartFolder(current.id));
			toastStore.info(`Deleted ${current.name}`);
		}, 'It could not be deleted.');
	}
</script>

{#if dialog.kind === 'new-smart-folder'}
	<SmartFolderDialog mode={{ kind: 'new' }} {onclose} onsaved={onclose} />
{:else if dialog.kind === 'edit-smart-folder'}
	<SmartFolderDialog mode={{ kind: 'edit', folder: dialog.folder }} {onclose} onsaved={onclose} />
{:else if dialog.kind === 'delete'}
	<Modal open title={`Delete “${dialog.name}”?`} {onclose}>
		<p class="m-0 text-[13px] text-text-primary">Its files stay in their folders.</p>
		{#if problem}<p class="m-0 mt-2 text-xs text-danger" role="alert">{problem}</p>{/if}
		{#snippet footer()}
			<Button variant="secondary" size="sm" onclick={onclose}>Cancel</Button>
			<Button variant="danger" size="sm" disabled={busy} onclick={remove}>Delete</Button>
		{/snippet}
	</Modal>
{:else}
	<Modal
		open
		title={dialog.kind === 'new-collection' ? 'New collection' : 'Rename collection'}
		{onclose}
	>
		<form
			class="flex flex-col gap-1.5 text-[13px] text-text-secondary"
			onsubmit={(event) => {
				event.preventDefault();
				saveName();
			}}
		>
			<label class="flex flex-col gap-1.5">
				<span>Name</span>
				<Input bind:value={name} selectOnFocus="all" />
			</label>
			{#if problem}<p class="m-0 text-xs text-danger" role="alert">{problem}</p>{/if}
		</form>
		{#snippet footer()}
			<Button variant="secondary" size="sm" onclick={onclose}>Cancel</Button>
			<Button variant="primary" size="sm" disabled={busy} onclick={saveName}>
				{dialog.kind === 'new-collection' ? 'Create' : 'Rename'}
			</Button>
		{/snippet}
	</Modal>
{/if}
