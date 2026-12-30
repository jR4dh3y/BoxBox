<svelte:options runes={true} />

<script lang="ts">
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import LoadError from '#lib/components/LoadError.svelte';
	import BrowseBrowser from '#lib/components/BrowseBrowser.svelte';

	const browser = isLocalDesktop()
		? import('#lib/components/desktop/BrowseWorkspace.svelte').then((module) => module.default)
		: BrowseBrowser;
</script>

<div class="browse-route-open h-dvh">
	{#await browser then Browser}
		<Browser />
	{:catch}<LoadError label="desktop workspace" inline />{/await}
</div>
