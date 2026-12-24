<script lang="ts">
	/** "Choose a starting point", above the drives on the Overview. */
	import { Cloud, Download, HardDrive } from 'lucide-svelte';
	import Button from '#lib/components/ui/Button.svelte';
	import type { StartingPoint } from '#lib/onboarding/startingPoint.svelte.js';

	let { startingPoint }: { startingPoint: StartingPoint } = $props();

	// Each release lists the Windows ZIP and the Linux AppImage, .deb and .rpm files.
	const RELEASES = 'https://github.com/jR4dh3y/BoxBox/releases/latest';

	const choiceClass =
		'flex w-full cursor-pointer items-start gap-3 rounded-lg border border-border-primary bg-surface-primary p-3 text-left transition-colors hover:border-border-focus hover:bg-surface-tertiary';
	const downloadClass =
		'inline-flex h-8 items-center gap-2 rounded bg-accent-solid px-3 text-[13px] font-medium text-white transition-colors hover:bg-accent-solid-hover';
</script>

<section
	aria-labelledby="starting-point-title"
	class="mx-4 mt-4 rounded-lg border border-border-primary bg-surface-secondary p-4 motion-safe:animate-rise-in sm:mx-6 sm:mt-6"
>
	{#if startingPoint.view === 'desktop'}
		<h2 id="starting-point-title" class="m-0 text-[15px] font-medium text-text-primary">
			Connect Google Drive on your computer
		</h2>
		<p class="mt-1 mb-0 max-w-prose text-[13px] text-text-secondary">
			The BoxBox desktop app connects Google Drive on your computer. Your Google sign-in stays on
			that computer, and your Drive files go between Google and it, not through this server.
		</p>
		<div class="mt-4 flex flex-wrap gap-2">
			<a class={downloadClass} href={RELEASES} target="_blank" rel="noopener noreferrer">
				<Download size={16} />Download BoxBox for Windows
			</a>
			<a class={downloadClass} href={RELEASES} target="_blank" rel="noopener noreferrer">
				<Download size={16} />Download BoxBox for Linux
			</a>
		</div>
		<p class="mt-2 mb-0 text-xs text-text-muted">
			On the download page, pick the file ending in windows-amd64.zip for Windows, or an AppImage
			for Linux.
		</p>
		<div class="mt-4 flex gap-2">
			<!-- The toolbar's history button is already called Back. -->
			<Button variant="secondary" onclick={startingPoint.reopen}>Back to choices</Button>
			<Button onclick={startingPoint.dismiss}>Done</Button>
		</div>
	{:else}
		<h2 id="starting-point-title" class="m-0 text-[15px] font-medium text-text-primary">
			Choose a starting point
		</h2>
		<p class="mt-1 mb-0 text-[13px] text-text-secondary">
			You can come back to this from Add location in the + menu.
		</p>
		<div class="mt-4 grid gap-2 sm:grid-cols-2">
			<button type="button" class={choiceClass} onclick={startingPoint.dismiss}>
				<HardDrive size={20} class="mt-0.5 shrink-0 text-text-secondary" />
				<span>
					<span class="block text-[13px] font-medium text-text-primary">Browse server files</span>
					<span class="block text-xs text-text-secondary">The drives on this server, below.</span>
				</span>
			</button>
			<button type="button" class={choiceClass} onclick={startingPoint.connectOnComputer}>
				<Cloud size={20} class="mt-0.5 shrink-0 text-text-secondary" />
				<span>
					<span class="block text-[13px] font-medium text-text-primary">
						Connect Google Drive on your computer
					</span>
					<span class="block text-xs text-text-secondary">With the BoxBox desktop app.</span>
				</span>
			</button>
		</div>
		<div class="mt-3">
			<Button variant="ghost" size="sm" onclick={startingPoint.dismiss}>Skip for now</Button>
		</div>
	{/if}
</section>
