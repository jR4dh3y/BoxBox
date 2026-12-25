<script lang="ts">
	import { page } from '$app/state';

	const token = $derived(page.params.token ?? '');
</script>

<svelte:head>
	<title>Invitation · BoxBox</title>
</svelte:head>

{#await import('#lib/components/InviteRedeemView.svelte') then { default: InviteRedeemView }}
	<InviteRedeemView {token} />
{:catch}
	<p class="p-6 text-sm text-danger">Unable to load invitation.</p>
{/await}
