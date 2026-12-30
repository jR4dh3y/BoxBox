<script lang="ts">
	import type { DriveStats } from '#lib/api/files.js';
	import type { ViewMode } from '#lib/types/files.js';
	import { Spinner } from '#lib/components/ui/index.js';
	import DriveCard from './DriveCard.svelte';
	import DriveList from './DriveList.svelte';

	interface Props {
		drives: DriveStats[];
		isLoading: boolean;
		viewMode: ViewMode;
		zoom: number;
		onOpen: (drive: DriveStats) => void;
		onFolderHover?: (path: string | null) => void;
	}

	let { drives, isLoading, viewMode, zoom, onOpen, onFolderHover }: Props = $props();
	// Fixed tracks let the Details pane slide in without stretching the remaining cards.
	// A lone drive gets wider tracks so it doesn't sit as a tiny stub in an empty Overview.
	const MULTI_DRIVE_WIDTHS = [360, 420, 480, 540, 600] as const;
	const LONE_DRIVE_WIDTHS = [460, 540, 600, 660, 720] as const;
	const cardWidth = $derived(
		drives.length === 1 ? (LONE_DRIVE_WIDTHS[zoom] ?? 540) : (MULTI_DRIVE_WIDTHS[zoom] ?? 420)
	);
</script>

<!-- The drive cards, or a drive list when the list view is chosen. The Overview scrolls them. -->
{#if isLoading}
	<div class="flex items-center gap-2 p-6 text-sm text-text-secondary">
		<Spinner size="sm" />
		<span>Loading drives...</span>
	</div>
{:else if drives.length === 0}
	<div class="p-6 text-sm text-text-secondary">No configured storage found</div>
{:else if viewMode === 'list'}
	<DriveList {drives} {zoom} {onOpen} {onFolderHover} />
{:else}
	<div
		class="grid gap-4 p-4 sm:p-6"
		style:grid-template-columns={`repeat(auto-fill, min(100%, ${cardWidth}px))`}
	>
		{#each drives as drive, index (drive.name)}
			<!-- The cards arrive one after another, as the desktop app's Overview cascades. -->
			<div class="motion-safe:animate-rise-in" style:animation-delay="{Math.min(index, 8) * 35}ms">
				<DriveCard {drive} {zoom} onClick={() => onOpen(drive)} {onFolderHover} />
			</div>
		{/each}
	</div>
{/if}
