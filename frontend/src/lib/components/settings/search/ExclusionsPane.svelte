<script lang="ts">
	/** What indexing leaves out: names such as node_modules or *.tmp, and whole folders. */
	import { FolderX, X } from 'lucide-svelte';
	import type { Exclusion } from '#lib/api/catalog.js';
	import type { SearchSettings } from '#lib/settings/search/searchSettings.svelte.js';
	import { Button, Input } from '#lib/components/ui/index.js';
	import ChoiceStrip from '../../ui/ChoiceStrip.svelte';
	import PaneHeader from '../PaneHeader.svelte';
	import FolderPicker from './FolderPicker.svelte';

	let { settings, onback }: { settings: SearchSettings; onback: () => void } = $props();

	const KINDS: readonly { value: Exclusion['kind']; label: string }[] = [
		{ value: 'name', label: 'Name' },
		{ value: 'path', label: 'Folder' }
	];
	let kind = $state<Exclusion['kind']>('name');
	let value = $state('');
	let picking = $state(false);
	const exclusions = $derived(
		settings.catalog.kind === 'ready' ? settings.catalog.value.exclusions : []
	);

	async function add(text: string) {
		const trimmed = text.trim();
		if (!trimmed) return;
		if (await settings.addExclusion(kind, trimmed)) value = '';
	}
</script>

{#if picking}
	<FolderPicker
		title="Leave out a folder"
		action="Leave out this folder"
		back="Exclusions"
		onback={() => (picking = false)}
		onpick={async (path) => {
			kind = 'path';
			await add(path);
			picking = false;
		}}
		problem={settings.problem}
		busy={settings.busy}
	/>
{:else}
	<div class="flex flex-col gap-4">
		<PaneHeader title="Exclusions" back="Search" {onback} />
		{#if settings.problem}
			<p class="m-0 text-xs text-danger" role="alert">{settings.problem}</p>
		{/if}
		<div
			class="flex flex-col divide-y divide-border-secondary overflow-hidden rounded-xl bg-surface-primary"
		>
			{#each exclusions as exclusion (exclusion.id)}
				<div class="flex min-h-11 items-center gap-3 px-3 py-1.5 text-[13px]">
					{#if exclusion.kind === 'path'}<FolderX
							size={16}
							class="shrink-0 text-text-secondary"
						/>{/if}
					<span
						class="min-w-0 flex-1 truncate text-text-primary {exclusion.kind === 'name'
							? 'font-mono text-xs'
							: ''}"
					>
						{exclusion.value}
					</span>
					<button
						type="button"
						class="toolbar-button"
						aria-label={`Stop leaving out ${exclusion.value}`}
						title="Remove"
						disabled={settings.busy}
						onclick={() => void settings.removeExclusion(exclusion.id)}
					>
						<X size={14} />
					</button>
				</div>
			{:else}
				<p class="m-0 px-3 py-3.5 text-[13px] text-text-secondary">Nothing is left out.</p>
			{/each}
		</div>
		<form
			class="flex flex-wrap items-center gap-2"
			onsubmit={(event) => {
				event.preventDefault();
				if (kind === 'name') void add(value);
				else picking = true;
			}}
		>
			<!-- The strip is drawn as tall as the field and the button beside it. -->
			<div class="w-40 shrink-0 [&_button]:min-h-6">
				<ChoiceStrip
					label="Leave out"
					options={KINDS}
					value={kind}
					onchange={(next) => (kind = next)}
				/>
			</div>
			{#if kind === 'name'}
				<div class="min-w-32 flex-1"><Input bind:value placeholder="*.tmp" /></div>
				<Button variant="secondary" size="sm" type="submit" disabled={settings.busy}>
					Leave out
				</Button>
			{:else}
				<Button variant="secondary" size="sm" type="submit">Choose a folder</Button>
			{/if}
		</form>
	</div>
{/if}
