<script lang="ts">
	/** "Choose a starting point", above the drives on the Overview. */
	import { untrack } from 'svelte';
	import { Cloud, Download, HardDrive } from 'lucide-svelte';
	import Button from '#lib/components/ui/Button.svelte';
	import { fetchServerInfo } from '#lib/api/system.js';
	import { desktopDownloads } from '#lib/onboarding/desktopDownloads.js';
	import type { StartingPoint } from '#lib/onboarding/startingPoint.svelte.js';

	let {
		startingPoint,
		onDismissed
	}: {
		startingPoint: StartingPoint;
		/** The card is gone, so the Overview takes focus. */
		onDismissed: () => void;
	} = $props();

	// Asked while the choices show, so the desktop screen links the server's own release. Until
	// the server answers, or if it cannot, the links name the latest release.
	let serverVersion = $state<string | null>(null);
	void fetchServerInfo().then(
		(info) => (serverVersion = info.version),
		() => undefined
	);
	const downloads = $derived(desktopDownloads(serverVersion));

	const view = $derived(startingPoint.view);
	let heading = $state<HTMLHeadingElement>();
	let shown = false;
	// A screen change removes the pressed button, so its title takes focus and is read out. On
	// arrival only Add location's card does, and only when the menu took focus with it.
	$effect(() => {
		void view;
		untrack(focusTitle);
	});
	function focusTitle(): void {
		const lost = document.activeElement === null || document.activeElement === document.body;
		if (lost && (shown || startingPoint.requested)) heading?.focus();
		shown = true;
	}

	function dismiss(): void {
		startingPoint.dismiss();
		onDismissed();
	}

	const choiceClass =
		'flex w-full cursor-pointer items-start gap-3 rounded-lg border border-border-primary bg-surface-primary p-3 text-left transition-colors hover:border-border-focus hover:bg-surface-tertiary';
	const downloadClass =
		'inline-flex h-8 items-center gap-2 rounded bg-accent-solid px-3 text-[13px] font-medium text-white transition-colors hover:bg-accent-solid-hover';
</script>

<section
	aria-labelledby="starting-point-title"
	class="mx-4 mt-4 rounded-lg border border-border-primary bg-surface-secondary p-4 motion-safe:animate-rise-in sm:mx-6 sm:mt-6"
>
	<h2
		bind:this={heading}
		id="starting-point-title"
		tabindex="-1"
		class="m-0 text-[15px] font-medium text-text-primary outline-none"
	>
		{view === 'desktop' ? 'Connect Google Drive on your computer' : 'Choose a starting point'}
	</h2>
	{#if view === 'desktop'}
		<p class="mt-1 mb-0 max-w-prose text-[13px] text-text-secondary">
			The BoxBox desktop app connects Google Drive on your computer. Your Google sign-in stays on
			that computer, and your Drive files go between Google and it, not through this server.
		</p>
		<div class="mt-4 flex flex-wrap gap-2">
			<!-- A new tab, so a failed download leaves this screen in place. -->
			<a class={downloadClass} href={downloads.windows} target="_blank" rel="noopener noreferrer">
				<Download size={16} />Download BoxBox for Windows
			</a>
			<a class={downloadClass} href={downloads.linux} target="_blank" rel="noopener noreferrer">
				<Download size={16} />Download BoxBox for Linux
			</a>
		</div>
		<p class="mt-2 mb-0 max-w-prose text-xs text-text-muted">
			On Windows, extract the ZIP and open boxbox.exe. On Linux, allow the file to run as a program
			in its Properties, then open it.
		</p>
		<p class="mt-1 mb-0 text-xs text-text-muted">
			Linux on ARM, or the download did not start?
			<a
				class="text-text-secondary underline hover:text-text-primary"
				href={downloads.release}
				target="_blank"
				rel="noopener noreferrer"
			>
				See all downloads
			</a>
		</p>
		<div class="mt-4 flex gap-2">
			<!-- The toolbar's history button is already called Back. -->
			<Button variant="secondary" onclick={startingPoint.reopen}>Back to choices</Button>
			<Button onclick={dismiss}>Done</Button>
		</div>
	{:else}
		<p class="mt-1 mb-0 text-[13px] text-text-secondary">
			You can come back to this from Add location in the + menu.
		</p>
		<div class="mt-4 grid gap-2 sm:grid-cols-2">
			<button type="button" class={choiceClass} onclick={dismiss}>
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
			<Button variant="ghost" size="sm" onclick={dismiss}>Skip for now</Button>
		</div>
	{/if}
</section>
