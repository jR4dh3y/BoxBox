<script lang="ts">
	import { ChevronDown, HardDrive, RefreshCw } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';
	import {
		fetchStorageOverview,
		rescanStorage,
		statusLabel,
		type StorageOverview
	} from '#lib/api/storage.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';

	let overview = $state<StorageOverview | null>(null);
	let busy = $state(false);
	let error = $state('');
	let expanded = $state(false);

	async function refresh(rescan: boolean, signal?: AbortSignal) {
		busy = true;
		error = '';
		try {
			const result = rescan ? (await rescanStorage()).overview : await fetchStorageOverview(signal);
			if (!signal?.aborted) overview = result;
			if (rescan) void browseRequests.changed();
		} catch (err) {
			if (!signal?.aborted) error = err instanceof Error ? err.message : 'Unable to check storage.';
		} finally {
			if (!signal?.aborted) busy = false;
		}
	}

	$effect(() => {
		void accountStore.storageRevision;
		const controller = new AbortController();
		void refresh(false, controller.signal);
		return () => controller.abort();
	});
</script>

<div class="relative">
	<h1 tabindex="-1" class="pr-24">Server storage</h1>
	<div class="absolute top-0 right-0">
		<Button variant="ghost" size="sm" disabled={busy} onclick={() => refresh(true)}>
			<RefreshCw size={14} class={busy ? 'motion-safe:animate-spin' : ''} />
			Rescan
		</Button>
	</div>
</div>
{#if error}
	<p role="alert" class="my-3 text-sm text-danger">{error}</p>
{/if}
{#if overview?.roots.length}
	<ul
		class="m-0 max-h-56 list-none divide-y divide-border-secondary overflow-y-auto rounded-lg border border-border-primary p-0"
		aria-live="polite"
	>
		{#each overview.roots as root (root.name)}
			<li class="flex items-center gap-3 px-3 py-3">
				<HardDrive size={18} class="shrink-0 text-text-secondary" />
				<div class="min-w-0 flex-1">
					<div class="truncate text-[13px] font-medium">{root.name}</div>
					<div class="truncate text-xs text-text-muted" title={root.path}>{root.path}</div>
				</div>
				<span
					class="flex items-center gap-1.5 text-xs text-text-secondary"
					title={root.statusReason}
				>
					<span
						class="size-1.5 shrink-0 rounded-full {root.status === 'available'
							? 'bg-success'
							: root.status === 'read_only'
								? 'bg-warning'
								: 'bg-danger'}"
					></span>
					{statusLabel(root.status)}
				</span>
			</li>
		{/each}
	</ul>
{:else if overview}
	<p class="text-sm text-text-secondary">No drives detected.</p>
{/if}

<button
	type="button"
	class="mt-3 inline-flex h-8 cursor-pointer items-center gap-1 text-[13px] text-text-secondary hover:text-text-primary"
	aria-expanded={expanded}
	onclick={() => (expanded = !expanded)}
>
	Missing a drive?
	<ChevronDown size={14} class="transition-transform {expanded ? 'rotate-180' : ''}" />
</button>
{#if expanded}
	{#await import('#lib/components/settings/MissingDrivePane.svelte') then { default: MissingDrivePane }}
		<MissingDrivePane />
	{:catch}
		<p role="alert" class="text-sm text-danger">
			Couldn’t load diagnostics. Close and reopen to retry.
		</p>
	{/await}
{/if}
