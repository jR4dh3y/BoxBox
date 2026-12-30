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
		WALLPAPER_DISPLAY_OPTIONS,
		normalizeBackgroundImageMode,
		type BackgroundImageMode
	} from '#lib/utils/wallpaper.js';
	import { pickOption } from '#lib/settings/options.js';
	import type { Preferences, PreferenceProblem } from '#lib/settings/preferences.js';
	import WallpaperPreview from './wallpaper/WallpaperPreview.svelte';
	import { Check, ImagePlus, Trash2 } from 'lucide-svelte';
	import SettingsRow from './SettingsRow.svelte';
	import ChoiceStrip from '../ui/ChoiceStrip.svelte';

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

{#if nativePicker}
	<input bind:this={nativeInput} type="file" class="hidden" onchange={handleNativeFile} />
{/if}
<WallpaperPreview
	image={hasWallpaper ? 'var(--wallpaper-image)' : undefined}
	mode={normalizeBackgroundImageMode(settings.backgroundImageMode)}
/>
<div class="mt-4 flex flex-wrap items-center justify-between gap-2">
	<div class="min-w-0 flex-1">
		<h4 class="text-base font-semibold">Wallpaper</h4>
		{#if wallpaperLabel}
			<p class="truncate text-xs text-text-secondary" title={wallpaperLabel}>
				{wallpaperLabel}
			</p>
		{/if}
	</div>
	<div class="flex shrink-0 items-center gap-2">
		{#if hasWallpaper}
			<Button
				variant="secondary"
				size="icon"
				title="Remove wallpaper"
				onclick={() => void run(preferences.clearWallpaper())}
				disabled={applying}
			>
				<Trash2 size={16} /><span class="sr-only">Remove</span>
			</Button>
		{/if}
		<Button variant="tonal" onclick={chooseWallpaper} disabled={applying}>
			<ImagePlus size={15} />{hasWallpaper ? 'Change' : 'Choose wallpaper'}
		</Button>
	</div>
</div>
{#if hasWallpaper}
	<div class="motion-safe:animate-fade-in">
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
	</div>
{/if}

<section class="mt-5 mb-5" aria-labelledby="accent-title">
	<div
		class="mb-3 flex flex-wrap items-center justify-between gap-2 max-sm:grid max-sm:grid-cols-1"
	>
		<h3 id="accent-title" class="text-base font-semibold">Accent color</h3>
		<ChoiceStrip
			label="Accent color source"
			options={accentSources}
			value={settings.accentColorSource}
			onchange={(source) => {
				accentDraft = null;
				preferences.setAccentColorSource(source);
			}}
		/>
	</div>
	{#if settings.accentColorSource === 'wallpaper'}
		{#if hasWallpaper && accentTheme.current.kind !== 'ready'}
			<p role="status" class="text-[13px] text-text-secondary motion-safe:animate-fade-in">
				{#if accentTheme.current.kind === 'unavailable'}
					Couldn’t match this wallpaper. Using {settings.accentColor
						? 'your custom color'
						: 'default blue'}.
				{:else}
					Matching wallpaper…
				{/if}
			</p>
		{/if}
	{:else}
		<div class="flex flex-wrap items-center justify-between gap-3 motion-safe:animate-fade-in">
			<div
				class="flex max-w-full flex-wrap items-center gap-x-2 gap-y-3 py-1 sm:gap-3"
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
						class="grid size-6 cursor-pointer place-items-center rounded-full shadow-inner outline-offset-3 aria-pressed:outline-2 motion-safe:transition-transform motion-safe:hover:scale-110 sm:size-7"
						style:background-color={color}
						style:outline-color={color}
					>
						{#if selectedColor === color}
							<Check size={16} strokeWidth={3} class="text-black/70" />
						{/if}
					</button>
				{/each}
			</div>

			<div class="flex items-center gap-2">
				<input
					type="color"
					value={normalizeAccentColor(settings.accentColor) ?? DEFAULT_ACCENT_COLOR}
					oninput={handleAccentColor}
					aria-label="Choose accent color"
					class="h-9 w-10 cursor-pointer rounded-xl bg-surface-primary p-1"
				/>
				<input
					type="text"
					value={accentText}
					placeholder={DEFAULT_ACCENT_COLOR}
					oninput={handleAccentText}
					onblur={() => (accentDraft = null)}
					aria-label="Accent color hex value"
					aria-invalid={!accentIsValid}
					class="h-9 w-24 rounded-xl border bg-surface-primary px-2 text-[13px] text-text-primary placeholder:text-text-muted focus:border-border-focus focus:outline-none {accentIsValid
						? 'border-border-primary'
						: 'border-danger'}"
				/>
				<Button
					variant="secondary"
					size="sm"
					onclick={resetAccent}
					disabled={!settings.accentColor}
				>
					Default
				</Button>
			</div>
		</div>
	{/if}
</section>
<h3 class="mb-1 text-base font-semibold">Files and folders</h3>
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
			showHiddenFiles={settings.showHiddenFiles}
			file={nativeFile}
			onapply={applyWallpaper}
			onclose={closePicker}
		/>
	{:catch}
		<LoadError label="wallpaper picker" onClose={closePicker} />
	{/await}
{/if}
