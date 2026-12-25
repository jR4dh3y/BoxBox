<svelte:head>
	<title>Sign in · BoxBox</title>
</svelte:head>

{#await import('#lib/components/LoginView.svelte') then { default: LoginView }}
	<LoginView />
{:catch}
	<p class="p-6 text-center text-sm text-danger">Unable to load sign-in page.</p>
{/await}
