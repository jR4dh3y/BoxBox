<script lang="ts">
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { Button, Select, Toggle } from '#lib/components/ui/index.js';
	import LoadError from '#lib/components/LoadError.svelte';
	import {
		DEFAULT_ACCENT_COLOR,
		getBackgroundImageLabel,
		isValidAccentColor,
		normalizeAccentColor
	} from '#lib/utils/appearance.js';
	import type { AccentColorSource } from '#lib/utils/appearance.js';
	import { accentTheme } from '#lib/theme/accent.svelte.js';
	import {
		getWallpaperBackgroundStyle,
		WALLPAPER_DISPLAY_OPTIONS,
		normalizeBackgroundImageMode,
		type BackgroundImageMode
	} from '#lib/utils/wallpaper.js';
	import { pickOption } from '#lib/settings/options.js';
	import type { Preferences, PreferenceProblem } from '#lib/settings/preferences.js';
	import { Check } from 'lucide-svelte';
	import SettingsRow from './SettingsRow.svelte';

	let { preferences }: { preferences: Preferences } = $props();
	const accentSources: Array<{ value: AccentColorSource; label: string }> = [
		{ value: 'wallpaper', label: 'From wallpaper' },
		{ value: 'manual', label: 'Custom' }
	];

	const settings = $derived(settingsStore.current);
	const wallpaperLabel = $derived(
		settings.backgroundImageName ?? getBackgroundImageLabel(settings.backgroundImage)
	);
	const hasWallpaper = $derived(settings.backgroundImage !== null);

	const palette = [
		['Blue', DEFAULT_ACCENT_COLOR],
		['Iris', '#9780ff'],
		['Orchid', '#cf70ee'],
		['Rose', '#fb78aa'],
		['Coral', '#ff7866'],
		['Amber', '#edaa44'],
		['Mint', '#44cc99'],
		['Teal', '#39bcd7']
	];
	const selectedColor = $derived(
		settings.accentColorSource === 'manual'
			? (settings.accentColor ?? DEFAULT_ACCENT_COLOR).toLowerCase()
			: null
	);
	const fit = $derived(
		getWallpaperBackgroundStyle(normalizeBackgroundImageMode(settings.backgroundImageMode))
	);
	// The text field can hold a half-typed color; only a complete one is applied.
	let accentDraft = $state<string | null>(null);
	const accentText = $derived(accentDraft ?? settings.accentColor ?? '');
	const accentIsValid = $derived(isValidAccentColor(accentText.trim() === '' ? null : accentText));
	let pickerOpen = $state(false);
	let applying = $state(false);
	// The desktop's files are already local, so Choose opens the native picker directly.
	const nativePicker = isLocalDesktop();
	const activeHardwareAcceleration =
		typeof document !== 'undefined' &&
		document.documentElement.dataset.hardwareAcceleration !== 'false';
	let nativeInput = $state<HTMLInputElement>();
	let nativeFile = $state<File>();

	function chooseWallpaper() {
		if (!nativePicker) {
			pickerOpen = true;
			return;
		}
		nativeInput?.click();
	}

	function handleNativeFile(event: Event & { currentTarget: HTMLInputElement }) {
		const picked = event.currentTarget.files?.[0];
		event.currentTarget.value = '';
		if (!picked) return;
		nativeFile = picked;
		pickerOpen = true;
	}

	function closePicker() {
		pickerOpen = false;
		nativeFile = undefined;
	}

	function handleAccentText(event: Event & { currentTarget: HTMLInputElement }) {
		const value = event.currentTarget.value.trim();
		accentDraft = event.currentTarget.value;
		if (value === '') preferences.setAccentColor(null);
		else if (normalizeAccentColor(value)) preferences.setAccentColor(value);
	}

	function handleAccentColor(event: Event & { currentTarget: HTMLInputElement }) {
		accentDraft = null;
		preferences.setAccentColor(event.currentTarget.value);
	}

	function resetAccent() {
		accentDraft = null;
		preferences.setAccentColor(null);
	}

	async function run(change: Promise<PreferenceProblem>) {
		applying = true;
		const problem = await change;
		applying = false;
		if (problem) toastStore.error(problem, 8000);
	}

	function applyWallpaper(selection: {
		backgroundImage: string;
		name: string;
		mode: BackgroundImageMode;
	}) {
		closePicker();
		void run(preferences.setWallpaper(selection.backgroundImage, selection.name, selection.mode));
	}
</script>

{#if nativePicker}
	<SettingsRow label="Hardware acceleration">
		<Toggle
			checked={settings.hardwareAcceleration}
			label="Hardware acceleration"
			showLabel={false}
			onchange={(hardwareAcceleration) => preferences.update({ hardwareAcceleration })}
		/>
	</SettingsRow>
	{#if settings.hardwareAcceleration !== activeHardwareAcceleration}
		<p class="mb-3 text-xs text-text-muted" role="status">Restart BoxBox to apply this change.</p>
	{/if}
{/if}

<div class="mb-4 flex items-center justify-between gap-2 sm:pr-4">
	<h3 class="text-xl font-semibold tracking-tight">Wallpaper</h3>
	<div class="flex min-w-0 items-center gap-2">
		{#if wallpaperLabel}
			<span
				class="max-w-20 truncate text-xs text-text-secondary sm:max-w-36"
				title={wallpaperLabel}
			>
				{wallpaperLabel}
			</span>
		{/if}
		{#if nativePicker}
			<!-- No accept: see WALLPAPER_FILE_ACCEPT. -->
			<input bind:this={nativeInput} type="file" class="hidden" onchange={handleNativeFile} />
		{/if}
		<Button variant="secondary" size="sm" onclick={chooseWallpaper} disabled={applying}>
			{hasWallpaper ? 'Change' : 'Choose'}
		</Button>
		{#if hasWallpaper}
			<Button
				variant="secondary"
				size="sm"
				onclick={() => void run(preferences.clearWallpaper())}
				disabled={applying}
			>
				Remove
			</Button>
		{/if}
	</div>
</div>
<div
	class="relative mb-5 h-36 overflow-hidden rounded-2xl bg-surface-primary sm:h-48"
	style:background-image={hasWallpaper ? 'var(--wallpaper-image)' : "url('/alpine.svg')"}
	style:background-position={fit.position}
	style:background-size={fit.size}
	style:background-repeat={fit.repeat}
	aria-hidden="true"
>
	<div
		class="absolute bottom-0 left-1/2 flex h-[80%] w-3/5 max-w-80 -translate-x-1/2 overflow-hidden rounded-t-xl border border-b-0 border-white/20 bg-surface-secondary/90 shadow-2xl backdrop-blur-sm"
	>
		<div class="flex w-1/4 flex-col gap-3 bg-black/20 px-[4%] py-4">
			<span class="h-1.5 w-2/3 rounded bg-text-muted/60"></span>
			<span class="-mx-1 h-3 rounded bg-accent"></span>
			<span class="h-1 rounded bg-text-muted/40"></span>
			<span class="h-1 rounded bg-text-muted/40"></span>
		</div>
		<div class="flex flex-1 flex-col gap-2 px-[7%] pt-3">
			<span class="mb-1 h-3 rounded bg-surface-primary"></span>
			{#each ['#f1ad55', '#ff8195', '#65cfa4'] as color (color)}
				<span class="flex items-center gap-2">
					<span
						class="size-3 rounded-sm sm:size-4"
						style:background-color={settings.fileIconTints ? color : 'var(--color-accent)'}
					></span>
					<span class="h-1.5 flex-1 rounded bg-text-muted/35"></span>
					<span class="h-1.5 w-1/5 rounded bg-text-muted/20"></span>
				</span>
			{/each}
		</div>
	</div>
</div>
{#if hasWallpaper}
	<SettingsRow label="Wallpaper fit">
		<div class="w-40">
			<Select
				label="Wallpaper fit"
				options={WALLPAPER_DISPLAY_OPTIONS}
				value={normalizeBackgroundImageMode(settings.backgroundImageMode)}
				disabled={applying}
				onchange={(value) => {
					const mode = pickOption(WALLPAPER_DISPLAY_OPTIONS, value);
					if (mode) void run(preferences.setWallpaperMode(mode));
				}}
			/>
		</div>
	</SettingsRow>
	<SettingsRow label="Tint components from wallpaper">
		<Toggle
			checked={settings.wallpaperTint}
			label="Tint components from wallpaper"
			showLabel={false}
			onchange={(wallpaperTint) => preferences.update({ wallpaperTint })}
		/>
	</SettingsRow>
	<SettingsRow label="Frosted glass">
		<Toggle
			checked={settings.frostedGlass}
			label="Frosted glass"
			showLabel={false}
			disabled={applying}
			onchange={(frosted) => void run(preferences.setFrostedGlass(frosted))}
		/>
	</SettingsRow>
{/if}

<SettingsRow label="Accent color">
	<div
		class="w-40"
		title={accentTheme.current.kind === 'ready'
			? accentTheme.current.color.toUpperCase()
			: undefined}
	>
		<label for="accent-color-source" class="sr-only">Accent color source</label>
		<Select
			id="accent-color-source"
			options={accentSources}
			value={settings.accentColorSource}
			swatch={settings.accentColorSource === 'wallpaper' ? 'var(--color-accent-base)' : undefined}
			onchange={(value) => {
				const source = pickOption(accentSources, value);
				if (source) preferences.setAccentColorSource(source);
			}}
		/>
	</div>
</SettingsRow>
<div
	class="flex justify-between gap-1 py-4 sm:justify-start sm:gap-4"
	role="group"
	aria-label="Accent colors"
>
	{#each palette as [name, color] (name)}
		<button
			type="button"
			title={name}
			aria-label={name}
			aria-pressed={selectedColor === color}
			onclick={() => {
				accentDraft = null;
				preferences.setAccentColor(color);
			}}
			class="grid size-7 cursor-pointer place-items-center rounded-full shadow-inner outline-offset-3 aria-pressed:outline-2 motion-safe:transition-transform motion-safe:hover:scale-110 sm:size-8"
			style:background-color={color}
			style:outline-color={color}
		>
			{#if selectedColor === color}
				<Check size={16} strokeWidth={3} class="text-black/70" />
			{/if}
		</button>
	{/each}
</div>
{#if settings.accentColorSource === 'wallpaper'}
	<p
		role="status"
		class={!hasWallpaper || accentTheme.current.kind === 'ready'
			? 'sr-only'
			: 'm-0 py-2 text-xs text-text-secondary'}
	>
		{#if !hasWallpaper}
			Choose a wallpaper first
		{:else if accentTheme.current.kind === 'ready'}
			Wallpaper accent {accentTheme.current.color.toUpperCase()}
		{:else if accentTheme.current.kind === 'unavailable'}
			No usable color; using {settings.accentColor ? 'your custom color' : 'default blue'}
		{:else}
			Matching wallpaper…
		{/if}
	</p>
{:else}
	<SettingsRow label="Custom color">
		<div class="flex items-center gap-2">
			<input
				type="color"
				value={normalizeAccentColor(settings.accentColor) ?? DEFAULT_ACCENT_COLOR}
				oninput={handleAccentColor}
				aria-label="Choose accent color"
				class="h-8 w-9 cursor-pointer rounded border border-border-primary bg-surface-primary p-0.5"
			/>
			<input
				type="text"
				value={accentText}
				placeholder={DEFAULT_ACCENT_COLOR}
				oninput={handleAccentText}
				onblur={() => (accentDraft = null)}
				aria-label="Accent color hex value"
				aria-invalid={!accentIsValid}
				class="h-8 w-24 rounded border bg-surface-primary px-2 text-[13px] text-text-primary placeholder:text-text-muted focus:border-border-focus focus:outline-none {accentIsValid
					? 'border-border-primary'
					: 'border-danger'}"
			/>
			<Button variant="secondary" size="sm" onclick={resetAccent} disabled={!settings.accentColor}>
				Default
			</Button>
		</div>
	</SettingsRow>
{/if}
<SettingsRow label="Color file icons by type">
	<Toggle
		checked={settings.fileIconTints}
		label="Color file icons by type"
		showLabel={false}
		onchange={(fileIconTints) => preferences.update({ fileIconTints })}
	/>
</SettingsRow>
<SettingsRow label="Folder previews">
	<Toggle
		checked={settings.folderPreviews}
		label="Folder previews"
		showLabel={false}
		onchange={(folderPreviews) => preferences.update({ folderPreviews })}
	/>
</SettingsRow>
{#if pickerOpen}
	<!-- The picker loads on first open, so it stays out of the settings window's first download. -->
	{#await import('./wallpaper/WallpaperPickerModal.svelte') then { default: WallpaperPickerModal }}
		<WallpaperPickerModal
			open
			currentMode={normalizeBackgroundImageMode(settings.backgroundImageMode)}
			frostedGlass={settings.frostedGlass}
			showHiddenFiles={settings.showHiddenFiles}
			file={nativeFile}
			onapply={applyWallpaper}
			onclose={closePicker}
		/>
	{:catch}
		<LoadError label="wallpaper picker" onClose={closePicker} />
	{/await}
{/if}
