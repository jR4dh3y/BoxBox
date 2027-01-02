<script lang="ts">
	/**
	 * One indexed folder: whether its contents are read, what it may send to the processor, and
	 * reading it again, deleting what was processed or removing it from search.
	 */
	import { DATA_KINDS, type DataKind, type IndexedFolder } from '#lib/api/catalog.js';
	import type { SearchSettings } from '#lib/settings/search/searchSettings.svelte.js';
	import { folderWord, KIND_NAMES, providerName, watchLine } from '#lib/settings/search/words.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { fullDate } from '#lib/utils/dateFormat.js';
	import { Button, Toggle } from '#lib/components/ui/index.js';
	import PaneHeader from '../PaneHeader.svelte';
	import SettingsRow from '../SettingsRow.svelte';
	import { TONES } from './tones.js';

	let {
		settings,
		folder,
		onback,
		onremoved
	}: {
		settings: SearchSettings;
		folder: IndexedFolder;
		onback: () => void;
		onremoved: () => void;
	} = $props();

	type Asking = 'forget' | 'remove' | null;
	let asking = $state<Asking>(null);
	const word = $derived(folderWord(folder));
	const processing = $derived(
		settings.processing.kind === 'ready' ? settings.processing.value : null
	);
	const sends = $derived(processing !== null && processing.provider !== 'off');
	const files = $derived(
		folder.files === 1 ? '1 file' : `${folder.files.toLocaleString('en-US')} files`
	);

	function consent(kind: DataKind, allowed: boolean) {
		const next = allowed
			? DATA_KINDS.filter((entry) => entry === kind || folder.consent.includes(entry))
			: folder.consent.filter((entry) => entry !== kind);
		void settings.setConsent(folder.id, next);
	}

	async function confirm() {
		const what = asking;
		asking = null;
		if (what === 'forget') await settings.forget(folder.id);
		else if (what === 'remove' && (await settings.removeFolder(folder.id))) onremoved();
	}
</script>

<div class="flex flex-col gap-4">
	<PaneHeader title={folder.name} back="Search" {onback} />
	{#if settings.problem}
		<p class="m-0 text-xs text-danger" role="alert">{settings.problem}</p>
	{/if}
	<div class="px-2">
		<SettingsRow label="State">
			<span
				class="min-w-0 text-right text-xs {TONES[word.tone]}"
				title={folder.state.kind === 'unavailable' ? folder.state.reason : undefined}
			>
				{folder.state.kind === 'unavailable' && folder.state.reason
					? `${word.text}. ${folder.state.reason}`
					: word.text}
			</span>
		</SettingsRow>
		<SettingsRow label="Where">
			<span class="min-w-0 truncate text-xs text-text-secondary">{folder.path}, {files}</span>
		</SettingsRow>
		<SettingsRow label="Changes">
			<span class="min-w-0 text-right text-xs text-text-secondary">{watchLine(folder)}</span>
		</SettingsRow>
		<SettingsRow label="Added">
			<span class="min-w-0 text-xs text-text-secondary">
				{folder.addedBy}, {fullDate(folder.addedAt, settingsStore.current.dateFormat)}
			</span>
		</SettingsRow>
		<SettingsRow label="Read contents">
			<Toggle
				checked={folder.readContents}
				label="Read contents"
				showLabel={false}
				disabled={settings.busy}
				onchange={(read) => void settings.setReadContents(folder.id, read)}
			/>
		</SettingsRow>
	</div>

	{#if sends && processing}
		<div class="flex flex-col gap-1">
			<h4 class="m-0 px-2 text-[15px] font-semibold text-text-primary">
				May send to {providerName(processing.provider)}
			</h4>
			<div class="px-2">
				{#each DATA_KINDS as kind (kind)}
					<SettingsRow label={KIND_NAMES[kind]}>
						<Toggle
							checked={folder.consent.includes(kind)}
							label={KIND_NAMES[kind]}
							showLabel={false}
							disabled={settings.busy}
							onchange={(allowed) => consent(kind, allowed)}
						/>
					</SettingsRow>
				{/each}
			</div>
		</div>
	{/if}

	{#if asking}
		<div class="flex flex-wrap items-center justify-end gap-2 px-2 text-[13px] text-text-primary">
			<span class="mr-auto">
				{asking === 'remove'
					? `Remove ${folder.name} from search? Its files stay.`
					: `Delete what was processed from ${folder.name}? Its consent is withdrawn too.`}
			</span>
			<Button variant="secondary" size="sm" onclick={() => (asking = null)}>Cancel</Button>
			<Button variant="danger" size="sm" onclick={() => void confirm()}>
				{asking === 'remove' ? 'Remove' : 'Delete'}
			</Button>
		</div>
	{:else}
		<div class="flex flex-wrap gap-2 px-2">
			<Button
				variant="secondary"
				size="sm"
				disabled={settings.busy}
				onclick={() => void settings.rescan(folder.id)}
			>
				Rescan
			</Button>
			<Button
				variant="secondary"
				size="sm"
				disabled={settings.busy}
				onclick={() => (asking = 'forget')}
			>
				Delete what was processed
			</Button>
			<Button
				variant="secondary"
				size="sm"
				disabled={settings.busy}
				onclick={() => (asking = 'remove')}
			>
				Remove folder
			</Button>
		</div>
	{/if}
</div>
