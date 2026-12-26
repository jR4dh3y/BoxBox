<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { startingPoint } from '#lib/onboarding/startingPoint.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import WelcomeSteps from './WelcomeSteps.svelte';
	import Button from '#lib/components/ui/Button.svelte';

	const me = $derived(accountStore.me);
	let retrying = $state(false);

	async function retry() {
		retrying = true;
		await accountStore.load();
		retrying = false;
	}
	const bypass = $derived(
		isLocalDesktop() ||
			authStore.isDevelopment ||
			(me && !startingPoint.shouldAutoOpen(me.username))
	);

	$effect(() => {
		if (bypass) void goto(resolve('browse'), { replace: true });
	});
</script>

{#if !bypass}
	<div class="welcome">
		{#if me}
			{#key authStore.sessionRevision}
				<WelcomeSteps {me} fromSetup={page.url.searchParams.get('from') === 'setup'} />
			{/key}
		{:else if me === null}
			<div class="welcome-card flex items-center justify-between gap-3" role="alert">
				Couldn’t load your account.
				<Button disabled={retrying} onclick={retry}>Retry</Button>
			</div>
		{/if}
	</div>
{/if}
