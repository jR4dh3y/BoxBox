<svelte:options runes={true} />

<script lang="ts">
	import { page } from '$app/state';

	const view = $derived(
		import.meta.env.DEV
			? page.params.page === 'avatars'
				? import('../avatars/AvatarCatalog.svelte')
				: page.params.page === 'gallery'
					? import('../gallery/Gallery.svelte')
					: undefined
			: undefined
	);
</script>

{#if view}
	{#await view then { default: View }}
		<View />
	{/await}
{/if}
