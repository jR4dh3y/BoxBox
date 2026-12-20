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
</script>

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
<SettingsRow label="Default sort direction">
	<div class="w-40">
		<Select
			label="Default sort direction"
			options={SORT_DIR_OPTIONS}
			value={settings.defaultSortDir}
			onchange={(value) => {
				const defaultSortDir = pickOption(SORT_DIR_OPTIONS, value);
				if (defaultSortDir) preferences.update({ defaultSortDir });
			}}
		/>
	</div>
</SettingsRow>
<SettingsRow label="Default view">
	<div class="w-40">
		<Select
			label="Default view"
			options={VIEW_MODE_OPTIONS}
			value={settings.defaultViewMode}
			onchange={(value) => {
				const defaultViewMode = pickOption(VIEW_MODE_OPTIONS, value);
				if (defaultViewMode) preferences.update({ defaultViewMode });
			}}
		/>
	</div>
</SettingsRow>
<SettingsRow label="Remember view per folder">
	<Toggle
		checked={settings.viewPerFolder}
		label="Remember view per folder"
		showLabel={false}
		onchange={(viewPerFolder) => preferences.update({ viewPerFolder })}
	/>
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
<SettingsRow label="Templates folder">
	<!-- Chosen from a folder's menu, as the web app has no folder picker. -->
	<div class="flex min-w-0 items-center gap-2">
		<span
			class="min-w-0 truncate text-text-secondary"
			title={settings.templatesFolder ?? 'Right-click a folder and choose Use as Templates Folder'}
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
{#if !settings.templatesFolder}
	<p class="pb-2 text-xs text-text-muted">
		Right-click a folder and choose Use as Templates Folder. Its files then show under New from
		Template.
	</p>
{/if}
