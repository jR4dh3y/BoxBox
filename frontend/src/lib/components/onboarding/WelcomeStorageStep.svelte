<script lang="ts">
	import { tick } from 'svelte';
	import { ArrowLeft, ChevronRight, HelpCircle } from 'lucide-svelte';
	import DriveCheck from './DriveCheck.svelte';
	import RescanButton from '../RescanButton.svelte';
	import { formatFileSize } from '#lib/utils/format.js';
	import type { WelcomeStorage } from '#lib/onboarding/storage.svelte.js';

	let { storage }: { storage: WelcomeStorage } = $props();

	let trigger = $state<HTMLButtonElement>();
	let back = $state<HTMLButtonElement>();

	async function showDiagnostics(expanded: boolean) {
		storage.expanded = expanded;
		await tick();
		(expanded ? back : trigger)?.focus({ preventScroll: true });
	}
</script>

<div class="-mx-[10px] h-full overflow-clip">
	<div class="welcome-track" style:--step={storage.expanded ? 1 : 0}>
		<div
			class="flex min-w-0 shrink-0 basis-full flex-col gap-4 px-[10px] pb-1"
			inert={storage.expanded}
		>
			<header class="flex items-center justify-between gap-2">
				<h1 tabindex="-1" class="mb-0!">Server storage</h1>
				<RescanButton disabled={storage.busy} onrescan={() => storage.refresh(true)} />
			</header>
			{#if storage.error}
				<p role="alert" class="text-sm text-danger">{storage.error}</p>
			{/if}
			{#if storage.drives?.length}
				<ul
					class="m-0 min-h-0 list-none divide-y divide-border-secondary overflow-y-auto p-0"
					aria-live="polite"
				>
					{#each storage.drives as drive (drive.mountPoint)}
						{@const usedBytes = Math.max(0, drive.totalBytes - drive.freeBytes)}
						{@const used = drive.totalBytes ? (100 * usedBytes) / drive.totalBytes : 0}
						{@const total = formatFileSize(drive.totalBytes, 1)}
						<li class="flex items-center gap-3 py-3 first:pt-1 last:pb-1">
							<span class="disk shrink-0" class:readonly={drive.readOnly} aria-hidden="true"></span>
							<div class="min-w-0 flex-1">
								<div class="flex items-center justify-between gap-2">
									<span class="truncate font-semibold" title={drive.mountPoint}>
										{drive.mountPoint === '/' ? 'System' : drive.device.replace('/dev/', '')}
									</span>
									<span
										class="shrink-0 text-xs text-text-secondary tabular-nums"
										title="{formatFileSize(drive.freeBytes, 1)} free of {total}"
									>
										<span class="sr-only">Used </span>{formatFileSize(usedBytes, 1)} / {total}
									</span>
								</div>
								<div
									class="capacity my-1.5 h-2 overflow-hidden rounded-sm bg-surface-elevated"
									aria-hidden="true"
								>
									<div
										class="h-full {used > 90 ? 'bg-warning' : 'bg-accent'}"
										style:width={used + '%'}
									></div>
								</div>
								<div class="flex items-center justify-between gap-3">
									<span
										class="min-w-0 truncate text-xs text-text-muted"
										title={drive.device + ' at ' + drive.mountPoint}
									>
										{drive.mountPoint === '/' ? drive.device : drive.mountPoint}
									</span>
									<span
										class="flex shrink-0 items-center gap-2 font-mono text-[11px] tracking-wide text-text-muted uppercase"
									>
										{drive.fsType}
										{#if drive.readOnly}
											<span
												class="rounded bg-surface-elevated px-1 text-[10px] font-medium text-text-secondary"
												title="Read only"
											>
												<span aria-hidden="true">RO</span><span class="sr-only">Read only</span>
											</span>
										{/if}
									</span>
								</div>
							</div>
						</li>
					{/each}
				</ul>
			{:else if storage.drives}
				<p class="text-sm text-text-secondary">No physical drives detected.</p>
			{/if}

			{#if storage.drives !== null || storage.error}
				<button
					type="button"
					bind:this={trigger}
					class="mt-auto flex min-h-11 w-full shrink-0 cursor-pointer items-center gap-2.5 rounded-2xl bg-surface-primary px-4 text-left text-sm font-medium transition-colors hover:bg-surface-tertiary"
					onclick={() => showDiagnostics(true)}
				>
					<HelpCircle size={17} class="text-accent" />
					Missing a drive?
					<ChevronRight size={16} class="ml-auto text-text-secondary" />
				</button>
			{/if}
		</div>
		<div class="flex min-w-0 shrink-0 basis-full flex-col px-[10px]" inert={!storage.expanded}>
			<button
				type="button"
				bind:this={back}
				class="mb-2 flex min-h-8 cursor-pointer items-center gap-1.5 self-start rounded-lg text-sm font-medium text-text-secondary transition-colors hover:text-text-primary"
				onclick={() => showDiagnostics(false)}
			>
				<ArrowLeft size={16} /> Server storage
			</button>
			<div class="-mx-[3px] min-h-0 overflow-y-auto px-[3px]">
				<h1 class="mb-3!" tabindex="-1">Missing a drive?</h1>
				<DriveCheck
					bind:path={storage.path}
					bind:readOnly={storage.readOnly}
					bind:check={storage.check}
				/>
			</div>
		</div>
	</div>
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
