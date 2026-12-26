<script lang="ts">
	import { onMount } from 'svelte';
	import { ChevronLeft, File as FileIcon, Folder, RefreshCw } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { listMyAccess, type EffectiveAccessEntry } from '#lib/api/people.js';
	import { accountStore } from '#lib/stores/account.svelte.js';

	let {
		onback,
		onopenpath
	}: {
		onback: () => void;
		onopenpath?: (path: string) => void;
	} = $props();

	let view = $state<
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; entries: EffectiveAccessEntry[] }
	>({ kind: 'loading' });

	async function load() {
		view = { kind: 'loading' };
		try {
			const res = await listMyAccess();
			view = { kind: 'ready', entries: res.entries };
		} catch (err) {
			view = {
				kind: 'error',
				message: err instanceof Error ? err.message : 'Unable to load access summary.'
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

	function describeCapabilities(entry: EffectiveAccessEntry): string {
		if (!entry.available) return 'Unavailable';
		const parts: string[] = [];
		if (entry.capabilities.view) parts.push('View');
		if (entry.capabilities.download) parts.push('Download');
		if (entry.capabilities.upload) parts.push('Upload');
		if (entry.capabilities.edit) parts.push('Edit');
		if (entry.capabilities.delete) parts.push('Delete');
		return parts.join(', ');
	}
</script>

<div class="flex flex-col gap-3 py-1">
	<div class="flex items-center justify-between gap-2 border-b border-border-secondary pb-2">
		<div class="flex items-center gap-2">
			<button
				type="button"
				class="flex h-7 w-7 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
				aria-label="Back to Account"
				onclick={onback}
			>
				<ChevronLeft size={16} />
			</button>
			<h3 class="m-0 text-sm font-medium text-text-primary">My access</h3>
		</div>
		<Button variant="secondary" size="sm" onclick={() => void load()}>
			<RefreshCw size={13} />
			Refresh
		</Button>
	</div>

	{#if view.kind === 'loading'}
		<div class="flex justify-center py-6"><Spinner /></div>
	{:else if view.kind === 'error'}
		<p class="m-0 text-[13px] text-danger" role="alert">{view.message}</p>
	{:else if view.entries.length === 0}
		<p class="m-0 py-4 text-[13px] text-text-secondary">
			No folders or files are currently shared with this account. Ask a server owner to grant folder
			access.
		</p>
	{:else}
		<ul
			class="m-0 list-none divide-y divide-border-secondary rounded border border-border-secondary p-0"
		>
			{#each view.entries as entry (`${entry.source}:${entry.path}`)}
				<li class="flex items-start justify-between gap-3 px-3 py-2.5">
					<div class="flex min-w-0 items-start gap-2.5">
						{#if entry.isDir}
							<Folder size={16} class="mt-0.5 shrink-0 text-text-secondary" />
						{:else}
							<FileIcon size={16} class="mt-0.5 shrink-0 text-text-secondary" />
						{/if}
						<div class="min-w-0">
							<div class="truncate text-[13px] font-medium text-text-primary">{entry.path}</div>
							<div class="mt-0.5 text-xs text-text-secondary">
								{entry.level === 'edit' ? 'Can edit' : 'View only'} · {entry.source}
								{#if entry.grantedBy}
									from {entry.grantedBy}
								{/if}
							</div>
							<div class="mt-0.5 text-[11px] text-text-muted">
								{describeCapabilities(entry)}
								{#if entry.readOnlyReason}
									· {entry.readOnlyReason}
								{/if}
							</div>
						</div>
					</div>
					{#if entry.available && entry.isDir && onopenpath}
						<Button variant="secondary" size="sm" onclick={() => onopenpath(entry.path)}>
							Open
						</Button>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
</div>
