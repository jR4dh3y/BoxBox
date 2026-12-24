<script lang="ts">
	/** The Overview: the drives, with "Choose a starting point" above them until it is put away. */
	import type { ComponentProps } from 'svelte';
	import DrivesView from './DrivesView.svelte';
	import LoadError from './LoadError.svelte';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { startingPoint } from '#lib/onboarding/startingPoint.svelte.js';

	let drives: ComponentProps<typeof DrivesView> = $props();
</script>

<div class="flex h-full flex-col">
	<!-- A server sign-in gets the card; a desktop window has none to start from. -->
	{#if !isLocalDesktop() && startingPoint.view !== 'hidden'}
		<!-- Most people have put it away, so it loads only while it shows. -->
		{#await import('./onboarding/StartingPoint.svelte') then { default: StartingPointCard }}
			<StartingPointCard {startingPoint} />
		{:catch}
			<LoadError label="starting point" inline />
		{/await}
	{/if}
	<div class="min-h-0 flex-1"><DrivesView {...drives} /></div>
</div>
