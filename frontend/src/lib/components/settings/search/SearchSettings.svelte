<script lang="ts">
	/**
	 * Settings → Search, for owners: the indexed folders, who processes data, and the catalog's
	 * data, as three tabs. A folder, the exclusions and Add folder open as their own panes.
	 */
	import { onDestroy, onMount, untrack } from 'svelte';
	import { SearchSettings } from '#lib/settings/search/searchSettings.svelte.js';
	import { catalogLive } from '#lib/library/catalogLive.svelte.js';
	import ChoiceStrip from '../../ui/ChoiceStrip.svelte';
	import SettingsHeader from '../SettingsHeader.svelte';
	import DataTab from './DataTab.svelte';
	import ExclusionsPane from './ExclusionsPane.svelte';
	import FolderDetails from './FolderDetails.svelte';
	import FolderPicker from './FolderPicker.svelte';
	import FoldersTab from './FoldersTab.svelte';
	import ProcessingTab from './ProcessingTab.svelte';

	type Tab = 'folders' | 'processing' | 'data';
	type Pane =
		{ kind: 'root' } | { kind: 'folder'; id: number } | { kind: 'exclusions' } | { kind: 'add' };

	const TABS: readonly { value: Tab; label: string }[] = [
		{ value: 'folders', label: 'Folders' },
		{ value: 'processing', label: 'Processing' },
		{ value: 'data', label: 'Data' }
	];

	const settings = new SearchSettings();
	onMount(() => void settings.refresh());
	onDestroy(() => settings.dispose());

	// Indexing and processing progress, and indexed files changing, read the page again.
	let seen = {
		status: catalogLive.status,
		files: catalogLive.files
	};
	$effect(() => {
		const status = catalogLive.status;
		const files = catalogLive.files;
		untrack(() => {
			if (status === seen.status && files === seen.files) return;
			seen = { status, files };
			settings.live();
		});
	});

	let tab = $state<Tab>('folders');
	let pane = $state<Pane>({ kind: 'root' });
	const back = () => {
		settings.problem = null;
		pane = { kind: 'root' };
	};
	// A folder removed meanwhile, here or by another owner, closes its pane.
	$effect(() => {
		if (pane.kind === 'folder' && settings.catalog.kind === 'ready' && !folder) untrack(back);
	});
	const folder = $derived.by(() => {
		if (pane.kind !== 'folder' || settings.catalog.kind !== 'ready') return undefined;
		const id = pane.id;
		return settings.catalog.value.folders.find((entry) => entry.id === id);
	});
</script>

{#key pane.kind}
	{#if pane.kind === 'root'}
		<div class="flex h-full flex-col">
			<SettingsHeader title="Search" />
			<div
				class="min-h-0 flex-1 overflow-y-auto px-4 pt-4 pb-6 motion-safe:animate-fade-in sm:px-8 sm:pt-1 sm:pb-8 lg:px-11"
			>
				<div class="mb-4">
					<ChoiceStrip
						tabs
						label="Search settings"
						options={TABS}
						value={tab}
						onchange={(value) => (tab = value)}
					/>
				</div>
				{#if settings.problem}
					<p class="m-0 mb-3 text-xs text-danger" role="alert">{settings.problem}</p>
				{/if}
				<div class="motion-safe:animate-fade-in" role="tabpanel">
					{#if tab === 'folders'}
						<FoldersTab
							{settings}
							onfolder={(id) => (pane = { kind: 'folder', id })}
							onexclusions={() => (pane = { kind: 'exclusions' })}
							onadd={() => (pane = { kind: 'add' })}
						/>
					{:else if tab === 'processing'}
						<ProcessingTab {settings} />
					{:else}
						<DataTab {settings} />
					{/if}
				</div>
			</div>
		</div>
	{:else}
		<div class="h-full overflow-y-auto px-4 pb-6 motion-safe:animate-fade-in sm:px-8 lg:px-11">
			{#if pane.kind === 'folder'}
				{#if folder}
					<FolderDetails {settings} {folder} onback={back} onremoved={back} />
				{/if}
			{:else if pane.kind === 'exclusions'}
				<ExclusionsPane {settings} onback={back} />
			{:else}
				<FolderPicker
					title="Add folder"
					action="Add this folder"
					onback={back}
					onpick={async (path) => {
						if (await settings.addFolder(path)) back();
					}}
					problem={settings.problem}
					busy={settings.busy}
				/>
			{/if}
		</div>
	{/if}
{/key}
