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
	import {
		RotateCcw,
		X,
		Cable,
		Info,
		Link2,
		Palette,
		SlidersHorizontal,
		UserRound
	} from 'lucide-svelte';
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

<Modal open label="Settings" size="settings" padded={false} {onclose}>
	<div
		class="relative flex h-[41rem] max-h-[calc(90dvh-2px)] flex-col max-sm:h-[48rem] sm:flex-row"
	>
		<aside
			class="flex shrink-0 flex-col bg-surface-primary max-sm:border-b max-sm:border-border-secondary sm:w-[22%] sm:min-w-44 sm:gap-6 sm:px-3 sm:py-7"
		>
			<h2 class="m-0 px-4 py-3 text-lg font-semibold tracking-tight sm:px-3 sm:py-0 sm:text-xl">
				Settings
			</h2>
			<nav
				class="flex justify-between gap-1 px-2 pb-2 sm:flex-col sm:justify-start sm:px-0"
				aria-label="Settings sections"
			>
				{#each sections as section (section.id)}
					{@const Icon = icons[section.id]}
					<button
						type="button"
						aria-label={section.label}
						class="flex min-h-11 flex-1 cursor-pointer flex-col items-center justify-center gap-1 rounded-[10px] py-1.5 text-[11px] transition-colors max-[370px]:text-[10px] sm:flex-row sm:justify-start sm:gap-3 sm:px-3 sm:text-sm {active ===
						section.id
							? 'bg-surface-elevated font-medium text-text-primary shadow-sm'
							: 'text-text-secondary hover:bg-surface-tertiary'}"
						aria-current={active === section.id ? 'page' : undefined}
						onclick={() => (active = section.id)}
					>
						<Icon size={17} class={active === section.id ? 'text-accent' : ''} />
						{#if section.id === 'links'}<span class="sm:hidden">Links</span><span
								class="hidden sm:inline"
							>
								{section.label}
							</span>{:else}{section.label}{/if}
					</button>
				{/each}
			</nav>
			<button
				type="button"
				class="mt-auto flex cursor-pointer items-center gap-2 rounded-lg px-3 py-2 text-[13px] text-text-muted hover:bg-surface-tertiary hover:text-text-primary max-sm:absolute max-sm:top-2 max-sm:right-12"
				onclick={resetPreferences}
				aria-label="Reset to defaults"
				title="Reset to defaults"
			>
				<RotateCcw size={15} /><span class="max-sm:hidden">Reset to defaults</span>
			</button>
		</aside>
		<button
			type="button"
			aria-label="Close"
			onclick={onclose}
			class="absolute top-2 right-3 z-10 grid size-8 cursor-pointer place-items-center rounded-full text-text-secondary hover:bg-surface-elevated hover:text-text-primary sm:top-2.5"
		>
			<X size={17} />
		</button>
		{#key active}
			<div class="min-h-0 min-w-0 flex-1 overflow-y-auto px-4 py-5 sm:p-8 lg:px-11">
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
