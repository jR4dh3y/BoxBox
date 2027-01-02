<script lang="ts">
	/**
	 * What the catalog keeps on disk, rebuilding it, and deleting what the processor made. The
	 * settings stay through both.
	 */
	import type { SearchSettings } from '#lib/settings/search/searchSettings.svelte.js';
	import { formatFileSize } from '#lib/utils/format.js';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import SettingsRow from '../SettingsRow.svelte';

	let { settings }: { settings: SearchSettings } = $props();

	type Asking = 'rebuild' | 'forget';
	const ACTIONS: readonly { id: Asking; label: string; action: string; question: string }[] = [
		{
			id: 'rebuild',
			label: 'Rebuild the catalog',
			action: 'Rebuild',
			question: 'Delete the catalog and index every folder again?'
		},
		{
			id: 'forget',
			label: 'Delete everything processed',
			action: 'Delete',
			question: 'Delete every word read from scans and recordings, and every vector?'
		}
	];
	let asking = $state<Asking | null>(null);

	async function confirm() {
		const what = asking;
		asking = null;
		if (what === 'rebuild') await settings.rebuild();
		else if (what === 'forget') await settings.forget();
	}
</script>

{#if settings.catalog.kind === 'loading'}
	<div class="flex justify-center py-6"><Spinner /></div>
{:else if settings.catalog.kind === 'failed'}
	<p class="m-0 text-[13px] text-danger" role="alert">{settings.catalog.message}</p>
{:else}
	{@const storage = settings.catalog.value.storage}
	<div class="px-2">
		<SettingsRow label="Settings">
			<span class="text-xs text-text-secondary">{formatFileSize(storage.settingsBytes)}</span>
		</SettingsRow>
		<SettingsRow label="Catalog">
			<span class="text-xs text-text-secondary">{formatFileSize(storage.catalogBytes)}</span>
		</SettingsRow>
		<SettingsRow label="Thumbnails">
			<span class="text-xs text-text-secondary">{formatFileSize(storage.thumbnailBytes)}</span>
		</SettingsRow>
		{#each ACTIONS as row (row.id)}
			{#if asking === row.id}
				<div
					class="flex min-h-11 flex-wrap items-center justify-end gap-2 border-b border-border-secondary py-2 text-[13px] last:border-b-0 sm:min-h-12"
				>
					<span class="mr-auto text-text-primary">{row.question}</span>
					<Button variant="secondary" size="sm" onclick={() => (asking = null)}>Cancel</Button>
					<Button variant="danger" size="sm" onclick={() => void confirm()}>{row.action}</Button>
				</div>
			{:else}
				<SettingsRow label={row.label}>
					<Button
						variant="secondary"
						size="sm"
						disabled={settings.busy}
						onclick={() => (asking = row.id)}
					>
						{row.action}
					</Button>
				</SettingsRow>
			{/if}
		{/each}
	</div>
{/if}
