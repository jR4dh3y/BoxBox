<script lang="ts">
	import type { DriveStats } from '#lib/api/files.js';
	import DeploymentIcon from './desktop/DeploymentIcon.svelte';
	import { HardDrive } from 'lucide-svelte';
	import { formatFileSize } from '#lib/utils/format.js';
	import { ProgressBar } from '#lib/components/ui/index.js';
	import { DRIVE_USAGE_BAR, DRIVE_USAGE_TEXT, driveUsageLevel } from '#lib/utils/driveUsage.js';
	import LoadError from '#lib/components/LoadError.svelte';
	import { useDriveName } from '#lib/browse/driveName.svelte.js';

	interface Props {
		drive: DriveStats;
		zoom: number;
		onClick?: () => void;
		/** Path of the folder under the pointer, or null once it leaves */
		onFolderHover?: (path: string | null) => void;
	}

	let { drive, zoom, onClick, onFolderHover }: Props = $props();

	const name = useDriveName(() => drive);

	const usedFormatted = $derived(formatFileSize(drive.usedBytes));
	const totalFormatted = $derived(formatFileSize(drive.totalBytes));
	const freeFormatted = $derived(formatFileSize(drive.freeBytes));

	const cardClass =
		'relative flex w-full cursor-pointer flex-wrap items-stretch gap-4 rounded-lg border border-border-primary bg-surface-secondary p-4 text-left transition-colors duration-150 hover:border-border-focus hover:bg-surface-tertiary';
	const distinctFsType = $derived(
		drive.fsType && drive.fsType !== drive.device ? drive.fsType : ''
	);
	const details = $derived(
		[drive.device || drive.serverName, distinctFsType].filter(Boolean).join(' · ')
	);
	const usageLevel = $derived(driveUsageLevel(drive.usedPct));
	// A drive that cannot say its size keeps every row, as the desktop app's cards do.
	const usageKnown = $derived(drive.totalBytes > 0 && Number.isFinite(drive.usedPct));

	function handleClickOutside(e: MouseEvent): void {
		if (name.menu && e.target !== null) name.closeMenu();
	}
</script>

<svelte:window onclick={handleClickOutside} />

{#snippet contents()}
	<div
		style:width={`min(24%, ${64 + zoom * 16}px)`}
		class="flex aspect-square shrink-0 items-center justify-center self-center rounded-md bg-surface-elevated text-text-secondary"
	>
		{#if drive.serverName}<DeploymentIcon
				icon={drive.serverIcon}
				size={22 + zoom * 3}
			/>{:else}<HardDrive size={22 + zoom * 3} />{/if}
	</div>

	<div class="flex min-w-0 flex-1 basis-36 flex-col gap-1.5">
		{#if name.renaming}
			<!-- Renaming is rare, so its field loads on first use. -->
			{#await import('./ui/InlineRename.svelte') then { default: InlineRename }}
				<InlineRename value={name.displayName} onSave={name.save} onCancel={name.cancel} />
			{:catch}
				<LoadError label="rename field" onClose={name.cancel} />
			{/await}
		{:else}
			<div class="flex min-w-0 flex-wrap items-start gap-x-2 gap-y-1">
				<span
					class="min-w-0 flex-1 basis-24 text-sm font-medium break-words text-text-primary"
					title={name.displayName}
				>
					{name.displayName}
				</span>
				<span
					class="inline-flex shrink-0 items-center rounded bg-surface-elevated px-2 py-0.5 text-xs font-medium whitespace-nowrap text-text-secondary"
				>
					{usageKnown ? totalFormatted : '—'}
				</span>
			</div>
		{/if}
		<div class="text-xs text-text-muted" title="{usedFormatted} used · {freeFormatted} free">
			{usageKnown ? `${usedFormatted} used · ${freeFormatted} free` : 'Usage unknown'}
			{#if drive.readOnly}
				<span class="ml-1 text-warning">· Read-only</span>
			{/if}
		</div>
		{#if drive.device || drive.serverName}
			<div class="truncate text-[11px] text-text-muted" title={details}>
				{#if drive.device}<span class="font-mono">
						{drive.device}
					</span>{:else}{drive.serverName}{/if}
				{#if distinctFsType}
					<span class="text-text-secondary"> · {distinctFsType}</span>
				{/if}
			</div>
		{/if}

		<div class="mt-0.5 flex items-center gap-3">
			<div class="flex-1">
				<ProgressBar
					value={usageKnown ? drive.usedPct : 0}
					size="sm"
					variant={DRIVE_USAGE_BAR[usageLevel]}
				/>
			</div>
			<span
				class="shrink-0 text-[11px] font-medium {usageKnown
					? DRIVE_USAGE_TEXT[usageLevel]
					: 'text-text-muted'}"
			>
				{usageKnown ? `${drive.usedPct.toFixed(1)}%` : '—'}
			</span>
		</div>
	</div>
{/snippet}

{#if name.renaming}
	<div class={cardClass}>{@render contents()}</div>
{:else}
	<button
		type="button"
		class={cardClass}
		onclick={onClick}
		onpointerenter={() => onFolderHover?.(drive.name)}
		onpointerleave={() => onFolderHover?.(null)}
		oncontextmenu={name.openMenu}
	>
		{@render contents()}
	</button>
{/if}

{#if name.menu && !name.renaming}
	{#await import('./DriveContextMenu.svelte') then { default: DriveContextMenu }}
		<DriveContextMenu
			x={name.menu.x}
			y={name.menu.y}
			hasCustomName={name.hasCustomName}
			onSelect={name.selectMenu}
			onClose={name.closeMenu}
		/>
	{:catch}
		<LoadError label="drive context menu" onClose={name.closeMenu} />
	{/await}
{/if}
