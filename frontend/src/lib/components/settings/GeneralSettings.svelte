<script lang="ts">
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { Button, Select, Toggle } from '#lib/components/ui/index.js';
	import {
		SORT_BY_OPTIONS,
		SORT_DIR_OPTIONS,
		VIEW_MODE_OPTIONS,
		DATE_FORMAT_OPTIONS,
		pickOption
	} from '#lib/settings/options.js';
	import type { Preferences } from '#lib/settings/preferences.js';
	import { START_LOCATION_OPTIONS } from '#lib/browse/startLocation.js';
	import SettingsRow from './SettingsRow.svelte';

	let { preferences }: { preferences: Preferences } = $props();

	const settings = $derived(settingsStore.current);
	const groups = ['Display', 'Folders', 'Interaction'];
	let active = $state('Display');
</script>

<h3 class="mb-4 text-xl font-semibold tracking-tight text-text-primary">Default view</h3>

<div class="mb-6 grid grid-cols-2 gap-3" role="group" aria-label="Default view">
	{#each VIEW_MODE_OPTIONS as mode (mode.value)}
		<button
			type="button"
			aria-pressed={settings.defaultViewMode === mode.value}
			onclick={() => preferences.update({ defaultViewMode: mode.value })}
			class="group cursor-pointer rounded-xl border border-border-primary bg-surface-primary p-2 text-[13px] font-medium transition-colors hover:bg-surface-tertiary aria-pressed:border-accent aria-pressed:bg-accent/5"
		>
			<span
				class="mx-auto mb-2 flex h-[94px] w-full items-end justify-center overflow-hidden rounded-lg bg-[url('/alpine.svg')] bg-cover bg-center"
				aria-hidden="true"
			>
				<span
					class="flex h-[70px] w-[72%] rounded-t-md bg-surface-secondary shadow-xl motion-safe:transition-transform motion-safe:group-hover:-translate-y-1"
				>
					<span class="w-1/4 rounded-tl-md bg-surface-tertiary"></span>
					<span
						class="grid flex-1 content-center gap-1.5 px-2 {mode.value === 'list'
							? 'grid-cols-1'
							: 'grid-cols-3'}"
					>
						{#each Array(mode.value === 'list' ? 3 : 6).keys() as i (i)}
							<span class="flex items-center gap-2">
								<span class="rounded-sm bg-accent {mode.value === 'list' ? 'size-2' : 'h-3 w-4'}"
								></span>
								{#if mode.value === 'list'}<span class="h-1 flex-1 rounded bg-text-muted/40"
									></span>{/if}
							</span>
						{/each}
					</span>
				</span>
			</span>
			{mode.label}
		</button>
	{/each}
</div>
<div
	class="mb-2 grid grid-cols-3 gap-1 rounded-xl bg-surface-primary p-1"
	role="group"
	aria-label="General settings"
>
	{#each groups as group (group)}
		<button
			type="button"
			class="cursor-pointer rounded-lg py-1.5 text-[13px] font-medium text-text-secondary hover:text-text-primary aria-pressed:bg-surface-elevated aria-pressed:text-text-primary aria-pressed:shadow-sm"
			aria-pressed={active === group}
			onclick={() => (active = group)}
		>
			{group}
		</button>
	{/each}
</div>
{#if active === 'Display'}
	<div class="px-2">
		<SettingsRow label="Show hidden files">
			<Toggle
				checked={settings.showHiddenFiles}
				label="Show hidden files"
				showLabel={false}
				onchange={(showHiddenFiles) => preferences.update({ showHiddenFiles })}
			/>
		</SettingsRow>
		<SettingsRow label="Show file extensions">
			<Toggle
				checked={settings.showFileExtensions}
				label="Show file extensions"
				showLabel={false}
				onchange={(showFileExtensions) => preferences.update({ showFileExtensions })}
			/>
		</SettingsRow>
		<SettingsRow label="Remember view per folder">
			<Toggle
				checked={settings.viewPerFolder}
				label="Remember view per folder"
				showLabel={false}
				onchange={(viewPerFolder) => preferences.update({ viewPerFolder })}
			/>
		</SettingsRow>
		<SettingsRow label="Show time in List view">
			<Toggle
				checked={settings.listShowTime}
				label="Show time in List view"
				showLabel={false}
				onchange={(listShowTime) => preferences.update({ listShowTime })}
			/>
		</SettingsRow>
		<SettingsRow label="Show date in Grid view">
			<Toggle
				checked={settings.gridShowDate}
				label="Show date in Grid view"
				showLabel={false}
				onchange={(gridShowDate) => preferences.update({ gridShowDate })}
			/>
		</SettingsRow>
	</div>
{:else if active === 'Folders'}
	<div class="px-2">
		<SettingsRow label="Start location">
			<div class="w-40">
				<Select
					label="Start location"
					options={START_LOCATION_OPTIONS}
					value={settings.startLocation}
					onchange={(value) => {
						const startLocation = pickOption(START_LOCATION_OPTIONS, value);
						if (startLocation) preferences.update({ startLocation });
					}}
				/>
			</div>
		</SettingsRow>
		<SettingsRow label="Default sort">
			<div class="w-40">
				<Select
					label="Default sort"
					options={SORT_BY_OPTIONS}
					value={settings.defaultSortBy}
					onchange={(value) => {
						const defaultSortBy = pickOption(SORT_BY_OPTIONS, value);
						if (defaultSortBy) preferences.update({ defaultSortBy });
					}}
				/>
			</div>
		</SettingsRow>
		<SettingsRow label="Sort direction">
			<div class="w-40">
				<Select
					label="Sort direction"
					options={SORT_DIR_OPTIONS}
					value={settings.defaultSortDir}
					onchange={(value) => {
						const defaultSortDir = pickOption(SORT_DIR_OPTIONS, value);
						if (defaultSortDir) preferences.update({ defaultSortDir });
					}}
				/>
			</div>
		</SettingsRow>
		<SettingsRow label="Date format">
			<div class="w-40">
				<Select
					label="Date format"
					options={DATE_FORMAT_OPTIONS}
					value={settings.dateFormat}
					onchange={(value) => {
						const dateFormat = pickOption(DATE_FORMAT_OPTIONS, value);
						if (dateFormat) preferences.update({ dateFormat });
					}}
				/>
			</div>
		</SettingsRow>
		<SettingsRow label="Templates folder">
			<div class="flex min-w-0 items-center gap-2">
				<span
					class="min-w-0 truncate text-text-secondary"
					title={settings.templatesFolder ??
						'Right-click a folder and choose Use as Templates Folder'}
				>
					{settings.templatesFolder ?? 'Not set'}
				</span>
				{#if settings.templatesFolder}
					<Button
						variant="secondary"
						size="sm"
						onclick={() => preferences.update({ templatesFolder: null })}
					>
						Clear
					</Button>
				{/if}
			</div>
		</SettingsRow>
	</div>
{:else}
	<div class="px-2">
		<SettingsRow label="Confirm before delete">
			<Toggle
				checked={settings.confirmDelete}
				label="Confirm before delete"
				showLabel={false}
				onchange={(confirmDelete) => preferences.update({ confirmDelete })}
			/>
		</SettingsRow>
		<SettingsRow label="Preview on single click">
			<Toggle
				checked={settings.previewOnSingleClick}
				label="Preview on single click"
				showLabel={false}
				onchange={(previewOnSingleClick) => preferences.update({ previewOnSingleClick })}
			/>
		</SettingsRow>
		<SettingsRow label="Selection checkboxes">
			<Toggle
				checked={settings.selectionCheckboxes}
				label="Selection checkboxes"
				showLabel={false}
				onchange={(selectionCheckboxes) => preferences.update({ selectionCheckboxes })}
			/>
		</SettingsRow>
		<SettingsRow label="Show details on hover">
			<Toggle
				checked={settings.hoverDetails}
				label="Show details on hover"
				showLabel={false}
				onchange={(hoverDetails) => preferences.update({ hoverDetails })}
			/>
		</SettingsRow>
	</div>
{/if}
