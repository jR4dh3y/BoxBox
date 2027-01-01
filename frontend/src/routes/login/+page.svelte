<script lang="ts">
	import type { LoadedLogin } from '#lib/auth/loginLoader.js';

	let loaded = $state<LoadedLogin | null>(null);
	let failed = $state(false);

	void import('#lib/auth/loginLoader.js')
		.then(({ getLoadedLogin, preloadLogin }) => getLoadedLogin() ?? preloadLogin())
		.then((result) => {
			loaded = result;
		})
		.catch(() => {
			failed = true;
		});
</script>

<svelte:head>
	<title>Sign in · BoxBox</title>
</svelte:head>

{#if loaded}
	<loaded.View loginMethods={loaded.loginMethods} />
{:else if failed}
	<p class="p-6 text-center text-sm text-danger">Unable to load sign-in page.</p>
{/if}
