<script lang="ts">
	import type { FileInfo } from '#lib/api/files.js';
	import { Button, Modal } from '#lib/components/ui/index.js';

	import { isNativePath } from '#lib/api/desktop.js';
	import NamePrompt from './NamePrompt.svelte';
	import type { NameDialog } from '#lib/browse/actions.svelte.js';
	type DeleteDialog = { open: boolean; items: FileInfo[] };

	let {
		nameDialog,
		canRename,
		onChoose,
		deleteDialog,
		onNameChange,
		onNameConfirm,
		onDeleteConfirm,
		onCloseName,
		onCloseDelete
	}: {
		nameDialog: NameDialog | null;
		canRename: boolean;
		onChoose: (type: NameDialog['type']) => void;
		deleteDialog: DeleteDialog;
		onNameChange: (name: string) => void;
		onNameConfirm: () => void;
		onDeleteConfirm: () => void;
		onCloseName: () => void;
		onCloseDelete: () => void;
	} = $props();

	const deleteToTrash = $derived(
		deleteDialog.items.length > 0 && deleteDialog.items.every((item) => isNativePath(item.path))
	);
	const deleteCount = $derived(deleteDialog.items.length);
	const deleteFirst = $derived(deleteDialog.items[0]);
</script>

{#if nameDialog}
	<NamePrompt
		dialog={nameDialog}
		{canRename}
		{onChoose}
		onchange={onNameChange}
		onconfirm={onNameConfirm}
		onclose={onCloseName}
	/>
{/if}

<Modal
	open={deleteDialog.open}
	title={deleteToTrash ? 'Move to Trash' : 'Delete'}
	onclose={onCloseDelete}
>
	<div class="flex flex-col gap-3 text-[13px] text-text-secondary">
		{#if deleteCount === 1 && deleteFirst}
			<p class="m-0 break-all">
				<span class="text-text-primary">{deleteFirst.name}</span>
				{deleteToTrash ? 'will be moved to Trash.' : 'will be deleted permanently.'}
			</p>
		{:else}
			<p class="m-0">
				{deleteCount} items {deleteToTrash
					? 'will be moved to Trash.'
					: 'will be deleted permanently.'}
			</p>
			<ul class="m-0 max-h-40 list-none overflow-auto p-0">
				{#each deleteDialog.items as item (item.path)}
					<li class="truncate py-0.5 text-text-primary" title={item.path}>{item.name}</li>
				{/each}
			</ul>
		{/if}
	</div>
	{#snippet footer()}
		<Button variant="danger" onclick={onDeleteConfirm}>
			{deleteToTrash ? 'Move to Trash' : 'Delete'}
		</Button>
	{/snippet}
</Modal>
