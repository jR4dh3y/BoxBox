<script lang="ts">
	import LoadError from '#lib/components/LoadError.svelte';
</script>

<svelte:head>
	<title>Welcome · BoxBox</title>
	<link rel="stylesheet" href="/welcome.css" />
</svelte:head>

{#await import('#lib/components/onboarding/WelcomeWizard.svelte') then { default: WelcomeWizard }}
	<WelcomeWizard />
{:catch}
	<LoadError label="setup" inline />
{/await}
