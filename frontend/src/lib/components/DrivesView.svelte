<script lang="ts">
	import { HardDrive } from 'lucide-svelte';
	import PaneMessage from './ui/PaneMessage.svelte';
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
	// Zoom sets the minimum track width. Keep a single drive from filling a wide window.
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
	<PaneMessage icon={HardDrive} message="No configured storage found" />
{:else if viewMode === 'list'}
	<DriveList {drives} {zoom} {onOpen} {onFolderHover} />
{:else}
	<div
		class="grid gap-4 p-4 sm:p-6"
		style:grid-template-columns={drives.length === 1
			? `min(100%, ${cardWidth}px)`
			: `repeat(auto-fit, minmax(min(100%, ${cardWidth}px), 1fr))`}
	>
		{#each drives as drive, index (drive.name)}
			<!-- The cards arrive one after another, as the desktop app's Overview cascades. -->
			<div class="motion-safe:animate-rise-in" style:animation-delay="{Math.min(index, 8) * 35}ms">
				<DriveCard {drive} {zoom} onClick={() => onOpen(drive)} {onFolderHover} />
			</div>
		{/each}
	</div>
{/if}
