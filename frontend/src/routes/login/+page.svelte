<script lang="ts">
	import { getLoadedLogin, preloadLogin } from '#lib/auth/loginLoader.js';

	const initial = getLoadedLogin();
	let loaded = $state(initial);
	let failed = $state(false);

	if (!initial) {
		void preloadLogin()
			.then((result) => {
				loaded = result;
			})
			.catch(() => {
				failed = true;
			});
	}
</script>

<svelte:head>
	<title>Sign in · BoxBox</title>
</svelte:head>

{#if loaded}
	<loaded.View loginMethods={loaded.loginMethods} />
{:else if failed}
	<p class="p-6 text-center text-sm text-danger">Unable to load sign-in page.</p>
{/if}
