<script lang="ts">
	import WindowPreview from '../../WindowPreview.svelte';
	import { getWallpaperBackgroundStyle, type BackgroundImageMode } from '#lib/utils/wallpaper.js';
	import type { ViewMode } from '#lib/types/files.js';

	let {
		image,
		mode,
		large = false,
		compact = false,
		view = 'list'
	}: {
		image?: string;
		mode: BackgroundImageMode;
		large?: boolean;
		compact?: boolean;
		view?: ViewMode;
	} = $props();
	const fit = $derived(getWallpaperBackgroundStyle(mode));
</script>

<span
	aria-hidden="true"
	class="flex w-full items-end justify-center overflow-hidden bg-surface-primary {large
		? 'h-[min(40dvh,21rem)] rounded-2xl max-sm:h-[min(32dvh,16rem)]'
		: compact
			? 'mb-2 h-24 rounded-lg sm:h-32'
			: 'mb-2 h-36 rounded-2xl sm:h-44'}"
	style:background-image={image ??
		'radial-gradient(ellipse at 50% 120%, var(--color-accent-muted), transparent 82%)'}
	style:background-position={fit.position}
	style:background-size={image ? fit.size : 'cover'}
	style:background-repeat={fit.repeat}
>
	<WindowPreview {compact} {view} />
</span>
