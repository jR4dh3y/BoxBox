<script lang="ts">
	import type { ViewMode } from '#lib/types/files.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { normalizeBackgroundImageMode } from '#lib/utils/wallpaper.js';
	import WallpaperPreview from './wallpaper/WallpaperPreview.svelte';

	let { mode }: { mode: ViewMode } = $props();
	const settings = $derived(settingsStore.current);
</script>

<WallpaperPreview
	image={settings.backgroundImage ? 'var(--wallpaper-image)' : undefined}
	mode={normalizeBackgroundImageMode(settings.backgroundImageMode)}
	view={mode}
	compact
/>
