<script lang="ts">
	import ConfirmDialog from '#lib/components/ui/ConfirmDialog.svelte';
	/**
	 * Settings, as a window over the file browser. Every change applies as soon as it is made.
	 */
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { onDestroy, onMount, setContext, untrack } from 'svelte';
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
		Search,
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
	import SettingsHeader, { SETTINGS_CLOSE } from './SettingsHeader.svelte';
	import { profileArtStore } from '#lib/settings/profileArt.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';

	let {
		onclose,
		initialSection = 'general',
		onopenpath
	}: {
		onclose: () => void;
		initialSection?: SettingsSection;
		onopenpath?: (path: string) => void;
	} = $props();

	setContext(SETTINGS_CLOSE, () => onclose());

	// Members never see Search; an account that turns owner sees it the next time Settings opens.
	const sections = settingsSections(isLocalDesktop(), accountStore.isOwner);
	const preferences = new Preferences();
	onMount(() => {
		void profileArtStore.load();
	});
	onDestroy(() => preferences.dispose());

	let active = $state<SettingsSection>(
		initialSettingsSection(
			sections,
			untrack(() => initialSection)
		)
	);
	const activeLabel = $derived(
		sections.find((section) => section.id === active)?.label ?? 'Settings'
	);

	const icons = {
		general: SlidersHorizontal,
		appearance: Palette,
		search: Search,
		links: Link2,
		account: UserRound,
		connections: Cable,
		about: Info
	};
	let confirmingReset = $state(false);
	async function resetPreferences() {
		confirmingReset = false;
		const problem = await preferences.reset();
		if (problem) toastStore.error(problem, 8000);
	}
</script>

<Modal open label="Settings" size="settings" padded={false} {onclose}>
	<div
		class="relative flex h-[41rem] max-h-[calc(90dvh-2px)] flex-col motion-safe:transition-colors max-sm:h-[48rem] sm:flex-row"
	>
		<aside
			class="flex shrink-0 flex-col bg-surface-primary motion-safe:transition-colors max-sm:border-b max-sm:border-border-secondary sm:w-[22%] sm:min-w-44 sm:gap-6 sm:px-3 sm:py-6"
		>
			<div class="flex items-center justify-between px-4 py-3 sm:px-3 sm:py-0">
				<h2 class="m-0 text-lg font-semibold tracking-tight sm:text-xl">Settings</h2>
				<div class="flex items-center gap-1 sm:hidden">
					<button
						type="button"
						class="grid size-8 cursor-pointer place-items-center rounded-md text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
						onclick={() => (confirmingReset = true)}
						aria-label="Reset to defaults"
						title="Reset to defaults"
					>
						<RotateCcw size={15} />
					</button>
					<button
						type="button"
						aria-label="Close"
						onclick={onclose}
						class="grid size-8 cursor-pointer place-items-center rounded-md text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
					>
						<X size={16} />
					</button>
				</div>
			</div>
			<nav
				class="grid px-1 pb-3 sm:flex sm:flex-col sm:gap-1 sm:px-0"
				style:grid-template-columns="repeat({sections.length}, minmax(0, 1fr))"
				aria-label="Settings sections"
			>
				{#each sections as section (section.id)}
					{@const Icon = icons[section.id]}
					<button
						type="button"
						aria-label={section.label}
						class="group flex min-h-11 min-w-0 cursor-pointer flex-col items-center justify-center gap-1 rounded-xl text-[11px] leading-4 font-medium text-text-secondary transition-colors hover:text-text-primary aria-[current=page]:text-text-primary sm:flex-row sm:justify-start sm:gap-3 sm:px-3 sm:text-sm sm:hover:bg-surface-tertiary sm:aria-[current=page]:bg-surface-elevated"
						aria-current={active === section.id ? 'page' : undefined}
						onclick={() => (active = section.id)}
					>
						<span
							class="grid h-7 w-12 place-items-center rounded-full group-aria-[current=page]:text-accent-icon motion-safe:transition-colors max-sm:group-hover:bg-surface-elevated max-sm:group-aria-[current=page]:bg-accent/20 sm:size-5"
						>
							<Icon size={18} strokeWidth={active === section.id ? 2.25 : 1.8} />
						</span>
						<span class="sm:hidden">
							{section.id === 'appearance'
								? 'Style'
								: section.id === 'links'
									? 'Links'
									: section.id === 'connections'
										? 'Servers'
										: section.label}
						</span>
						<span class="hidden sm:inline">{section.label}</span>
					</button>
				{/each}
			</nav>
			<button
				type="button"
				class="mt-auto hidden cursor-pointer items-center gap-2 rounded-lg px-3 py-2 text-[13px] text-text-muted hover:bg-surface-tertiary hover:text-text-primary sm:flex"
				onclick={() => (confirmingReset = true)}
				aria-label="Reset to defaults"
				title="Reset to defaults"
			>
				<RotateCcw size={15} /><span>Reset to defaults</span>
			</button>
		</aside>
		<div class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
			{#if active !== 'account' && active !== 'search'}
				<SettingsHeader title={activeLabel} />
			{/if}
			{#key active}
				<div
					class="min-h-0 min-w-0 flex-1 {active === 'account' || active === 'search'
						? 'overflow-hidden'
						: 'overflow-y-auto px-4 pt-4 pb-6 motion-safe:animate-fade-in sm:px-8 sm:pt-1 sm:pb-8 lg:px-11'}"
				>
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
					{:else if active === 'search'}
						{#await import('./search/SearchSettings.svelte') then { default: SearchSettings }}
							<SearchSettings />
						{:catch}
							<LoadError label="Search settings" inline />
						{/await}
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
	</div>
</Modal>

{#if confirmingReset}
	<ConfirmDialog
		question="Reset all preferences?"
		message="This removes your favorites and saved local wallpaper."
		action="Reset"
		oncancel={() => (confirmingReset = false)}
		onconfirm={resetPreferences}
	/>
{/if}
