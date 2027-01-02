<script lang="ts">
	import PaneMessage from './ui/PaneMessage.svelte';
	import { onMount } from 'svelte';
	import { Download, File as FileIcon, Folder, RefreshCw, Users } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { listSharedWithMe, type DirectShareRecord } from '#lib/api/people.js';
	import { getDownloadUrl } from '#lib/api/files.js';
	import { accountStore } from '#lib/stores/account.svelte.js';

	let {
		onOpenFolder
	}: {
		onOpenFolder: (path: string) => void;
	} = $props();

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; items: DirectShareRecord[] }
	>({ kind: 'loading' });

	async function load() {
		view = { kind: 'loading' };
		try {
			const res = await listSharedWithMe();
			view = { kind: 'ready', items: res.items };
		} catch (err) {
			view = {
				kind: 'error',
				message: err instanceof Error ? err.message : 'Unable to load shared items.'
			};
		}
	}

	onMount(() => {
		void load();
	});

	$effect(() => {
		void accountStore.accessRevision;
		if (accountStore.accessRevision > 0) void load();
	});

	function openItem(item: DirectShareRecord) {
		if (!item.available) return;
		if (item.isDir) {
			onOpenFolder(item.path);
		} else {
			window.open(getDownloadUrl(item.path), '_blank');
		}
	}
</script>

<div class="flex h-full flex-col overflow-hidden bg-surface-primary">
	<div
		class="flex flex-wrap items-center justify-between gap-2 border-b border-border-secondary px-4 py-2.5"
	>
		<div class="flex items-center gap-2">
			<Users size={16} class="text-text-secondary" />
			<h2 class="m-0 text-sm font-medium text-text-primary">Shared with me</h2>
		</div>
		<Button variant="secondary" size="sm" onclick={() => void load()}>
			<RefreshCw size={13} />
			Refresh
		</Button>
	</div>

	<div class="min-h-0 flex-1 overflow-y-auto p-4">
		{#if view.kind === 'loading'}
			<div class="flex justify-center py-10"><Spinner /></div>
		{:else if view.kind === 'error'}
			<PaneMessage error message={view.message} />
		{:else if view.items.length === 0}
			<PaneMessage icon={Users} message="Nothing shared with you yet" />
		{:else}
			<ul
				class="m-0 list-none divide-y divide-white/5 overflow-hidden rounded-xl bg-surface-secondary p-0"
			>
				{#each view.items as item (item.id)}
					<li
						class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5 hover:bg-surface-elevated"
					>
						<button
							type="button"
							class="flex min-w-0 flex-1 basis-48 cursor-pointer items-center gap-2.5 text-left disabled:cursor-not-allowed disabled:opacity-60"
							disabled={!item.available}
							onclick={() => openItem(item)}
						>
							{#if item.isDir}
								<Folder size={18} class="shrink-0 text-accent" />
							{:else}
								<FileIcon size={18} class="shrink-0 text-text-secondary" />
							{/if}
							<div class="min-w-0">
								<div class="truncate text-sm font-medium text-text-primary">{item.name}</div>
								<div class="truncate text-xs text-text-secondary">
									Shared by {item.grantedBy} · {item.level === 'edit' ? 'Can edit' : 'View only'}
									{#if !item.available}
										· Access unavailable or removed
									{/if}
								</div>
							</div>
						</button>
						{#if item.available}
							{#if item.isDir}
								<Button variant="secondary" size="sm" onclick={() => onOpenFolder(item.path)}>
									Open
								</Button>
							{:else}
								<Button
									variant="secondary"
									size="sm"
									onclick={() => window.open(getDownloadUrl(item.path), '_blank')}
								>
									<Download size={13} />
									Download
								</Button>
							{/if}
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</div>
</div>
