<script lang="ts">
	/** The indexed folders with their states, then exclusions and pause, then Add folder and Rescan. */
	import { ChevronRight, Folder, Plus, RotateCw } from 'lucide-svelte';
	import type { SearchSettings } from '#lib/settings/search/searchSettings.svelte.js';
	import { folderLine, folderWord } from '#lib/settings/search/words.js';
	import { Button, Spinner, Toggle } from '#lib/components/ui/index.js';
	import { TONES } from './tones.js';

	let {
		settings,
		onfolder,
		onexclusions,
		onadd
	}: {
		settings: SearchSettings;
		onfolder: (id: number) => void;
		onexclusions: () => void;
		onadd: () => void;
	} = $props();

	const row =
		'flex min-h-12 w-full items-center gap-3 px-3 py-2 text-left text-[13px] focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none';

	function exclusionsText(values: readonly string[]): string {
		if (values.length === 0) return 'None';
		const shown = values.slice(0, 3).join(', ');
		return values.length > 3 ? `${shown} and ${values.length - 3} more` : shown;
	}
</script>

{#if settings.catalog.kind === 'loading'}
	<div class="flex justify-center py-6"><Spinner /></div>
{:else if settings.catalog.kind === 'failed'}
	<p class="m-0 text-[13px] text-danger" role="alert">{settings.catalog.message}</p>
{:else}
	{@const catalog = settings.catalog.value}
	<div class="flex flex-col gap-3">
		<div
			class="flex flex-col divide-y divide-border-secondary overflow-hidden rounded-xl bg-surface-primary"
		>
			{#each catalog.folders as folder (folder.id)}
				{@const word = folderWord(folder)}
				<button
					type="button"
					class="{row} cursor-pointer hover:bg-surface-elevated"
					onclick={() => onfolder(folder.id)}
				>
					<Folder size={18} class="shrink-0 text-text-secondary" />
					<span class="flex min-w-0 flex-1 flex-col">
						<span class="truncate text-text-primary">{folder.name}</span>
						<span class="truncate text-xs text-text-muted">{folderLine(folder)}</span>
					</span>
					<span class="shrink-0 text-xs {TONES[word.tone]}">{word.text}</span>
					<ChevronRight size={15} class="shrink-0 text-text-secondary" />
				</button>
			{:else}
				<p class="m-0 px-3 py-3.5 text-[13px] text-text-secondary">No folders are indexed yet.</p>
			{/each}
		</div>

		<div
			class="flex flex-col divide-y divide-border-secondary overflow-hidden rounded-xl bg-surface-primary"
		>
			<button
				type="button"
				class="{row} cursor-pointer hover:bg-surface-elevated"
				onclick={onexclusions}
			>
				<span class="flex-1 text-text-primary">Exclusions</span>
				<span class="min-w-0 truncate text-xs text-text-muted">
					{exclusionsText(catalog.exclusions.map((exclusion) => exclusion.value))}
				</span>
				<ChevronRight size={15} class="shrink-0 text-text-secondary" />
			</button>
			<div class={row}>
				<span class="flex-1 text-text-primary">Pause indexing</span>
				<Toggle
					checked={catalog.paused}
					label="Pause indexing"
					showLabel={false}
					disabled={settings.busy}
					onchange={(paused) => void settings.pause(paused)}
				/>
			</div>
		</div>

		<div class="flex flex-wrap gap-2">
			<Button variant="secondary" size="sm" onclick={onadd}><Plus size={13} />Add folder</Button>
			{#if catalog.folders.length > 0}
				<Button
					variant="secondary"
					size="sm"
					disabled={settings.busy}
					onclick={() => void settings.rescan()}
				>
					<RotateCw size={13} />Rescan
				</Button>
			{/if}
		</div>
	</div>
{/if}
