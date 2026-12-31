<script lang="ts">
	/** Picks a folder on the server, from its drives down, as a pane of Settings. */
	import { onMount } from 'svelte';
	import { ChevronRight, Folder, HardDrive } from 'lucide-svelte';
	import { FolderBrowser } from '#lib/settings/search/folderBrowser.svelte.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import PaneHeader from '../PaneHeader.svelte';

	let {
		title,
		action,
		back = 'Search',
		onback,
		onpick,
		problem = null,
		busy = false
	}: {
		title: string;
		/** The button that picks the open folder. */
		action: string;
		back?: string;
		onback: () => void;
		onpick: (path: string) => void | Promise<void>;
		problem?: string | null;
		busy?: boolean;
	} = $props();

	const browser = new FolderBrowser(() => settingsStore.current.showHiddenFiles);
	onMount(() => void browser.open(''));
</script>

<div class="flex flex-col gap-3">
	<PaneHeader {title} {back} {onback} />
	<nav class="flex min-w-0 flex-wrap items-center gap-1 text-[13px]" aria-label="Folder">
		<button
			type="button"
			class="cursor-pointer rounded px-1 text-text-secondary hover:text-text-primary disabled:cursor-default disabled:text-text-primary"
			disabled={browser.path === ''}
			onclick={() => void browser.open('')}
		>
			Drives
		</button>
		{#each browser.crumbs as crumb, index (crumb.path)}
			<ChevronRight size={13} class="shrink-0 text-text-muted" />
			<button
				type="button"
				class="max-w-48 cursor-pointer truncate rounded px-1 text-text-secondary hover:text-text-primary disabled:cursor-default disabled:text-text-primary"
				disabled={index === browser.crumbs.length - 1}
				onclick={() => void browser.open(crumb.path)}
			>
				{crumb.name}
			</button>
		{/each}
	</nav>
	<div
		class="flex max-h-80 min-h-24 flex-col divide-y divide-border-secondary overflow-y-auto rounded-xl bg-surface-primary"
	>
		{#if browser.loading && browser.entries.length === 0}
			<div class="flex justify-center py-4"><Spinner /></div>
		{:else if browser.error}
			<p class="m-0 px-3 py-3.5 text-[13px] text-danger" role="alert">{browser.error}</p>
		{:else}
			{#each browser.entries as entry (entry.path)}
				<button
					type="button"
					class="flex min-h-11 cursor-pointer items-center gap-2.5 px-3 py-2 text-left text-[13px] text-text-primary hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none"
					onclick={() => void browser.open(entry.path)}
				>
					{#if browser.path === ''}
						<HardDrive size={16} class="shrink-0 text-text-secondary" />
					{:else}
						<Folder size={16} class="shrink-0 text-folder" />
					{/if}
					<span class="min-w-0 flex-1 truncate">{entry.name}</span>
					<ChevronRight size={14} class="shrink-0 text-text-secondary" />
				</button>
			{:else}
				<p class="m-0 px-3 py-3.5 text-[13px] text-text-secondary">No folders inside.</p>
			{/each}
		{/if}
	</div>
	{#if problem}<p class="m-0 text-xs text-danger" role="alert">{problem}</p>{/if}
	<div class="flex justify-end">
		<Button
			variant="primary"
			size="sm"
			disabled={browser.path === '' || busy}
			onclick={() => void onpick(browser.path)}
		>
			{action}
		</Button>
	</div>
</div>
