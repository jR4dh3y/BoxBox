<script lang="ts">
	import { page } from '$app/state';
</script>

<svelte:head>
	<title>Welcome · BoxBox</title>
	<link rel="stylesheet" href="/welcome.css" />
</svelte:head>

{#await import('#lib/components/onboarding/WelcomeWizard.svelte') then { default: WelcomeWizard }}
	<WelcomeWizard />
{:catch}
	<p class="p-6 text-sm text-danger" role="alert">
		Unable to load setup. <a href={page.url.href}>Reload</a>
	</p>
{/await}
