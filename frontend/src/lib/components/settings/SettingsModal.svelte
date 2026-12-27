<script lang="ts">
	/**
	 * Settings, as a window over the file browser. Every change applies as soon as it is made.
	 */
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { onDestroy, untrack } from 'svelte';
	import { Modal } from '#lib/components/ui/index.js';
	import LoadError from '#lib/components/LoadError.svelte';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { Preferences } from '#lib/settings/preferences.js';
	import { Cable, Info, Link2, Palette, SlidersHorizontal, UserRound } from 'lucide-svelte';
	import {
		initialSettingsSection,
		settingsSections,
		type SettingsSection
	} from '#lib/settings/sections.js';
	import GeneralSettings from './GeneralSettings.svelte';
	import AppearanceSettings from './AppearanceSettings.svelte';

	let {
		onclose,
		initialSection = 'general',
		onopenpath
	}: {
		onclose: () => void;
		initialSection?: SettingsSection;
		onopenpath?: (path: string) => void;
	} = $props();

	const sections = settingsSections(isLocalDesktop());
	const preferences = new Preferences();
	onDestroy(() => preferences.dispose());

	let active = $state<SettingsSection>(
		initialSettingsSection(
			sections,
			untrack(() => initialSection)
		)
	);

	const icons = {
		general: SlidersHorizontal,
		appearance: Palette,
		links: Link2,
		account: UserRound,
		connections: Cable,
		about: Info
	};
	async function resetPreferences() {
		if (
			!window.confirm(
				'Reset all preferences? This removes your favorites and saved local wallpaper.'
			)
		)
			return;
		const problem = await preferences.reset();
		if (problem) toastStore.error(problem, 8000);
	}
</script>

<Modal open title="Settings" size="lg" padded={false} {onclose}>
	{#snippet headerActions()}<button
			class="cursor-pointer px-2 py-1 text-xs text-text-muted hover:text-text-primary"
			onclick={resetPreferences}
		>
			Reset to defaults
		</button>{/snippet}
	<div class="flex h-[37rem] max-h-[calc(90dvh-3rem)] flex-col max-sm:h-[44rem] sm:flex-row">
		<nav
			class="flex shrink-0 justify-between gap-1 border-b border-border-secondary bg-surface-primary p-2 sm:w-44 sm:flex-col sm:justify-start sm:border-r sm:border-b-0 sm:p-3"
			aria-label="Settings sections"
		>
			{#each sections as section (section.id)}
				{@const Icon = icons[section.id]}
				<button
					type="button"
					aria-label={section.label}
					class="flex min-h-10 cursor-pointer flex-col items-center justify-center gap-1 rounded-lg px-1 py-1.5 text-[11px] transition-colors max-[370px]:text-[10px] sm:min-h-9 sm:flex-row sm:justify-start sm:gap-2.5 sm:px-2.5 sm:text-[13px] {active ===
					section.id
						? 'bg-surface-elevated font-medium text-text-primary'
						: 'text-text-secondary hover:bg-surface-tertiary'}"
					aria-current={active === section.id ? 'page' : undefined}
					onclick={() => (active = section.id)}
				>
					<Icon size={16} class={active === section.id ? 'text-accent' : ''} />
					{#if section.id === 'links'}<span class="sm:hidden">Links</span><span
							class="hidden sm:inline"
						>
							{section.label}
						</span>{:else}{section.label}{/if}
				</button>
			{/each}
		</nav>
		{#key active}
			<div class="min-h-0 min-w-0 flex-1 overflow-y-auto p-4 sm:p-6">
				{#if active !== 'account' && active !== 'general'}
					<h3 class="mb-4 text-xl font-semibold tracking-tight text-text-primary">
						{sections.find((section) => section.id === active)?.label}
					</h3>
				{/if}
				{#if active === 'general'}
					<GeneralSettings {preferences} />
				{:else if active === 'appearance'}
					<AppearanceSettings {preferences} />
				{:else if active === 'links'}
					{#await import('./ShareLinksSettings.svelte') then { default: ShareLinksSettings }}
						<ShareLinksSettings />
					{:catch}
						<LoadError label="shared links" inline />
					{/await}
				{:else if active === 'connections'}
					{#await import('../desktop/ServersPage.svelte') then { default: ServersPage }}
						<ServersPage onChanged={() => void browseRequests.changed()} />
					{:catch}<LoadError label="connections" inline />{/await}
				{:else if active === 'account'}
					{#await import('./AccountSettings.svelte') then { default: AccountSettings }}
						<AccountSettings {onclose} {onopenpath} />
					{:catch}
						<LoadError label="Account" inline />
					{/await}
				{:else if active === 'about'}
					{#await import('./AboutSettings.svelte') then { default: AboutSettings }}
						<AboutSettings />
					{:catch}<LoadError label="About" inline />{/await}
				{/if}
			</div>
		{/key}
	</div>
</Modal>
