<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { isLocalDesktop } from '#lib/api/desktop.js';

	const fromSetup = $derived(page.url.searchParams.get('from') === 'setup');
	const addMode = $derived(page.url.searchParams.get('mode') === 'add');

	onMount(() => {
		if (isLocalDesktop()) {
			void goto(resolve('browse'), { replaceState: true });
		}
	});
</script>

<svelte:head>
	<title>Welcome · BoxBox</title>
</svelte:head>

{#if !isLocalDesktop()}
	{#await import('#lib/components/onboarding/WelcomeWizard.svelte') then { default: WelcomeWizard }}
		<WelcomeWizard {fromSetup} {addMode} />
	{:catch}
		<p class="p-6 text-sm text-danger">Unable to load setup wizard.</p>
	{/await}
{/if}
