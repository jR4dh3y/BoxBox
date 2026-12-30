<script lang="ts">
	import { ChevronDown, HelpCircle } from 'lucide-svelte';
	import DriveCheck from './DriveCheck.svelte';
	import RescanButton from '../RescanButton.svelte';
	import { rescanStorage, storageDrives, type StorageDrive } from '#lib/api/storage.js';
	import { formatFileSize } from '#lib/utils/format.js';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';

	let drives = $state<StorageDrive[] | null>(null);
	let busy = $state(false);
	let error = $state('');
	let expanded = $state(false);
	let path = $state('');
	let readOnly = $state(false);

	async function refresh(rescan: boolean, signal?: AbortSignal) {
		busy = true;
		error = '';
		try {
			if (rescan) await rescanStorage();
			const result = await storageDrives(signal);
			if (!signal?.aborted) drives = result;
			if (rescan) void browseRequests.changed();
			return true;
		} catch (err) {
			if (!signal?.aborted) error = err instanceof Error ? err.message : 'Unable to check storage.';
			return false;
		} finally {
			if (!signal?.aborted) busy = false;
		}
	}

	$effect(() => {
		void accountStore.storageRevision;
		const controller = new AbortController();
		void refresh(false, controller.signal);
		return () => controller.abort();
	});
</script>

<div class="relative">
	<h1 tabindex="-1" class="pr-24">Server storage</h1>
	<div class="absolute top-0 right-0">
		<RescanButton variant="ghost" disabled={busy} onrescan={() => refresh(true)} />
	</div>
</div>
{#if error}
	<p role="alert" class="my-3 text-sm text-danger">{error}</p>
{/if}
{#if drives?.length}
	<ul
		class="m-0 max-h-60 list-none divide-y divide-border-secondary overflow-y-auto p-0"
		aria-live="polite"
	>
		{#each drives as drive (drive.mountPoint)}
			{@const used = drive.totalBytes ? 100 * (1 - drive.freeBytes / drive.totalBytes) : 0}
			<li class="flex items-center gap-3 first:pt-1 last:pb-1 {expanded ? 'py-2' : 'py-3'}">
				<span class="disk shrink-0" class:readonly={drive.readOnly} aria-hidden="true"></span>
				<div class="min-w-0 flex-1">
					<div class="flex items-center justify-between gap-2">
						<span class="truncate font-semibold" title={drive.mountPoint}>
							{drive.mountPoint === '/' ? 'System' : drive.device.replace('/dev/', '')}
						</span>
						<span class="shrink-0 text-xs text-text-secondary tabular-nums">
							{formatFileSize(drive.freeBytes, 1)} free of {formatFileSize(drive.totalBytes, 1)}
						</span>
					</div>
					<div
						class:hidden={expanded}
						class="capacity my-1.5 h-2 overflow-hidden rounded-sm bg-surface-elevated"
						aria-hidden="true"
					>
						<div
							class="h-full {used > 90 ? 'bg-warning' : 'bg-accent'}"
							style:width={used + '%'}
						></div>
					</div>
					<div
						class="truncate text-xs text-text-muted"
						title={drive.device + ' at ' + drive.mountPoint}
					>
						{drive.mountPoint === '/' ? drive.device : drive.mountPoint} · {drive.fsType}{drive.readOnly
							? ' · Read only'
							: ''}
					</div>
				</div>
			</li>
		{/each}
	</ul>
{:else if drives}
	<p class="text-sm text-text-secondary">No physical drives detected.</p>
{/if}

<div class="mt-4 rounded-2xl bg-surface-primary">
	<button
		type="button"
		class="flex min-h-11 w-full cursor-pointer items-center gap-2.5 rounded-2xl px-4 text-left text-sm font-medium transition-colors hover:bg-surface-tertiary"
		aria-expanded={expanded}
		onclick={() => (expanded = !expanded)}
	>
		<HelpCircle size={17} class="text-accent" />
		Missing a drive?
		<ChevronDown size={16} class="ml-auto text-text-secondary {expanded ? 'rotate-180' : ''}" />
	</button>
	{#if expanded}
		<div class="px-4 pt-1 pb-3">
			{#key drives}
				<DriveCheck bind:path bind:readOnly />
			{/key}
		</div>
	{/if}
</div>

<style>
	.capacity {
		mask-image: repeating-linear-gradient(90deg, black 0 3px, transparent 3px 5px);
	}
	.disk {
		position: relative;
		width: 45px;
		height: 32px;
		border: 1px solid #50535c;
		border-radius: 7px;
		background: linear-gradient(155deg, #666974, #242630 66%);
		box-shadow:
			0 3px 5px #0002,
			inset 0 -1px #171820;
	}
	.disk::before {
		content: '';
		position: absolute;
		inset: -4px -1px 9px;
		border-radius: 6px;
		background: linear-gradient(125deg, #f1f3fa, #979da9 72%, #c4c6cd);
		box-shadow:
			inset 0 1px #fff9,
			0 1px 1px #0008;
		transform: perspective(40px) rotateX(24deg);
	}
	.disk::after {
		content: '';
		position: absolute;
		bottom: 3px;
		right: 5px;
		width: 5px;
		height: 3px;
		border-radius: 2px;
		background: #7affba;
		box-shadow:
			0 0 4px #65ffbf9e,
			-22px 0 #0c1013,
			-18px 0 #0c1013,
			-14px 0 #0c1013;
	}
	.disk.readonly::after {
		background: #ffbd6b;
		box-shadow: none;
	}
</style>
