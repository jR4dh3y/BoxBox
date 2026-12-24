<script lang="ts">
	/** The Overview: the drives, with "Choose a starting point" above them until it is put away. */
	import { tick, type ComponentProps } from 'svelte';
	import DrivesView from './DrivesView.svelte';
	import LoadError from './LoadError.svelte';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { startingPoint } from '#lib/onboarding/startingPoint.svelte.js';

	let drives: ComponentProps<typeof DrivesView> = $props();
	let overview = $state<HTMLDivElement>();

	// The card's button goes with it, so focus moves to the first drive, or here while none shows.
	async function focusDrives(): Promise<void> {
		await tick();
		(overview?.querySelector('button') ?? overview)?.focus();
	}
</script>

<!-- One scroll for the card and the drives, so a short window or a high zoom reaches every button. -->
<div bind:this={overview} class="h-full overflow-auto outline-none" tabindex="-1">
	<!-- A server sign-in gets the card; a desktop window has none to start from. -->
	{#if !isLocalDesktop() && startingPoint.view !== 'hidden'}
		<!-- Most people have put it away, so it loads only while it shows. -->
		{#await import('./onboarding/StartingPoint.svelte') then { default: StartingPointCard }}
			<StartingPointCard {startingPoint} onDismissed={focusDrives} />
		{:catch}
			<LoadError label="starting point" inline />
		{/await}
	{/if}
	<DrivesView {...drives} />
</div>
