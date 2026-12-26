<script lang="ts">
	import { onMount } from 'svelte';
	import { File as FileIcon, Folder, RefreshCw, RotateCcw, Trash2 } from 'lucide-svelte';
	import { Button, Modal, Spinner } from '#lib/components/ui/index.js';
	import {
		deleteServerTrashItem,
		emptyServerTrash,
		listServerTrash,
		restoreServerTrash,
		type ServerTrashItem,
		type TrashRestoreConflict
	} from '#lib/api/trash.js';
	import { ApiRequestError } from '#lib/api/client.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { calendarDate, fullDate } from '#lib/utils/dateFormat.js';
	import { formatFileSize } from '#lib/utils/format.js';

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; items: ServerTrashItem[] }
	>({ kind: 'loading' });

	let busyId = $state<string | null>(null);
	let conflictItem = $state<ServerTrashItem | null>(null);
	let confirmDeleteTarget = $state<
		{ kind: 'single'; item: ServerTrashItem } | { kind: 'empty'; count: number } | null
	>(null);

	async function load() {
		view = { kind: 'loading' };
		try {
			const res = await listServerTrash();
			view = { kind: 'ready', items: res.items };
		} catch (err) {
			view = {
				kind: 'error',
				message: err instanceof Error ? err.message : 'Unable to load Trash.'
			};
		}
	}

	async function handleRestore(item: ServerTrashItem, conflict: TrashRestoreConflict = 'fail') {
		if (busyId) return;
		busyId = item.id;
		try {
			const res = await restoreServerTrash(item.id, conflict);
			conflictItem = null;
			toastStore.success(
				res.renamed
					? `Restored as ${res.restoredPath}`
					: `Restored ${item.name} to ${res.restoredPath}`
			);
			void browseRequests.changed();
			await load();
		} catch (err) {
			if (err instanceof ApiRequestError && err.code === 'TRASH_CONFLICT') {
				conflictItem = item;
			} else {
				toastStore.error(err instanceof Error ? err.message : 'Restore failed.');
			}
		} finally {
			busyId = null;
		}
	}

	async function handleConfirmDelete() {
		if (!confirmDeleteTarget) return;
		const target = confirmDeleteTarget;
		confirmDeleteTarget = null;
		try {
			if (target.kind === 'single') {
				await deleteServerTrashItem(target.item.id);
				toastStore.success(`Permanently deleted ${target.item.name}.`);
			} else {
				const res = await emptyServerTrash();
				toastStore.success(
					`Permanently deleted ${res.removed} item${res.removed === 1 ? '' : 's'}.`
				);
			}
			await load();
		} catch (err) {
			toastStore.error(err instanceof Error ? err.message : 'Permanent delete failed.');
		}
	}

	onMount(() => {
		void load();
	});
</script>

<div class="flex h-full flex-col overflow-hidden bg-surface-primary">
	<div class="flex items-center justify-between gap-2 border-b border-border-secondary px-4 py-2.5">
		<div class="flex items-center gap-2">
			<Trash2 size={16} class="text-text-secondary" />
			<h2 class="m-0 text-sm font-medium text-text-primary">Trash</h2>
		</div>
		<div class="flex items-center gap-2">
			{#if view.kind === 'ready' && view.items.length > 0}
				{@const count = view.items.length}
				<Button
					variant="secondary"
					size="sm"
					onclick={() => (confirmDeleteTarget = { kind: 'empty', count })}
				>
					Empty Trash
				</Button>
			{/if}
			<Button variant="secondary" size="sm" onclick={() => void load()}>
				<RefreshCw size={13} />
				Refresh
			</Button>
		</div>
	</div>

	<div class="min-h-0 flex-1 overflow-y-auto p-4">
		{#if view.kind === 'loading'}
			<div class="flex justify-center py-10"><Spinner /></div>
		{:else if view.kind === 'error'}
			<p class="m-0 text-sm text-danger" role="alert">{view.message}</p>
		{:else if view.items.length === 0}
			<div class="py-12 text-center text-sm text-text-secondary">
				Trash is empty. Retained items stay hidden from ordinary listings, search, and share links.
			</div>
		{:else}
			<ul
				class="m-0 list-none divide-y divide-border-secondary rounded border border-border-secondary p-0"
			>
				{#each view.items as item (item.id)}
					<li
						class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5 hover:bg-surface-elevated"
					>
						<div class="flex min-w-0 flex-1 items-start gap-2.5">
							{#if item.isDir}
								<Folder size={18} class="mt-0.5 shrink-0 text-text-secondary" />
							{:else}
								<FileIcon size={18} class="mt-0.5 shrink-0 text-text-secondary" />
							{/if}
							<div class="min-w-0">
								<div class="truncate text-sm font-medium text-text-primary">{item.name}</div>
								<div class="truncate text-xs text-text-secondary">
									Original location: {item.originalPath} · {formatFileSize(item.size)}
								</div>
								<div class="text-[11px] text-text-muted">
									Deleted {fullDate(item.deletedAt, settingsStore.current.dateFormat)} · Expires
									{calendarDate(item.expiresAt, settingsStore.current.dateFormat)}
								</div>
							</div>
						</div>
						<div class="flex shrink-0 items-center gap-1.5">
							<Button
								variant="secondary"
								size="sm"
								disabled={busyId !== null}
								onclick={() => void handleRestore(item, 'fail')}
							>
								<RotateCcw size={13} />
								Restore
							</Button>
							<Button
								variant="secondary"
								size="sm"
								disabled={busyId !== null}
								onclick={() => (confirmDeleteTarget = { kind: 'single', item })}
							>
								Delete permanently
							</Button>
						</div>
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</div>

{#if conflictItem}
	{@const item = conflictItem}
	<Modal open title="Item already exists" onclose={() => (conflictItem = null)}>
		<p class="m-0 text-sm text-text-primary">
			An item already exists at <span class="font-mono text-xs">{item.originalPath}</span>. BoxBox
			will not overwrite it without your choice.
		</p>
		{#snippet footer()}
			<Button variant="secondary" size="sm" onclick={() => (conflictItem = null)}>Cancel</Button>
			<Button
				variant="secondary"
				size="sm"
				disabled={busyId !== null}
				onclick={() => void handleRestore(item, 'keep_both')}
			>
				Keep both
			</Button>
			<Button
				variant="danger"
				size="sm"
				disabled={busyId !== null}
				onclick={() => void handleRestore(item, 'replace')}
			>
				Replace existing
			</Button>
		{/snippet}
	</Modal>
{/if}

{#if confirmDeleteTarget}
	<Modal open title="Delete permanently?" onclose={() => (confirmDeleteTarget = null)}>
		<p class="m-0 text-sm text-text-primary">
			{#if confirmDeleteTarget.kind === 'single'}
				Permanently delete 1 item ({confirmDeleteTarget.item.name})? This cannot be undone.
			{:else}
				Permanently delete {confirmDeleteTarget.count} item{confirmDeleteTarget.count === 1
					? ''
					: 's'} from Trash? This cannot be undone.
			{/if}
		</p>
		{#snippet footer()}
			<Button variant="secondary" size="sm" onclick={() => (confirmDeleteTarget = null)}>
				Cancel
			</Button>
			<Button variant="danger" size="sm" onclick={() => void handleConfirmDelete()}>
				Delete permanently
			</Button>
		{/snippet}
	</Modal>
{/if}
