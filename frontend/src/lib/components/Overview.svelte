<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { startingPoint } from '#lib/onboarding/startingPoint.svelte.js';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { onMount, type ComponentProps } from 'svelte';
	import { CONFIG } from '#lib/config.js';
	import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';
	import DrivesView from './DrivesView.svelte';

	let drives: ComponentProps<typeof DrivesView> = $props();

	// Always paint ready drives immediately. Only the spinner waits for the reveal.
	let arriving = $state(true);
	onMount(async () => {
		await document.activeViewTransition?.finished;
		arriving = false;
	});
	const showSpinner = createDelayedFlag(
		() => !arriving && drives.isLoading,
		CONFIG.ui.spinnerDelayMs
	);

	// Leave explicit folder, search and special-page links at their destination.
	$effect(() => {
		if (
			page.url.search ||
			isLocalDesktop() ||
			!authStore.isAuthenticated ||
			authStore.isDevelopment ||
			!accountStore.me ||
			accountStore.me.isDevelopment
		) {
			return;
		}
		if (startingPoint.shouldShow(accountStore.me.username)) {
			void goto(resolve('welcome'), { replace: true });
		}
	});
</script>

<div class="h-full overflow-auto outline-none" tabindex="-1">
	{#if !drives.isLoading || showSpinner.value}
		<DrivesView {...drives} />
	{/if}
</div>
