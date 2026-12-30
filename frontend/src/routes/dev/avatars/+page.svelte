<svelte:options runes={true} />

<script lang="ts">
	const catalog = import.meta.env.DEV ? import('./AvatarCatalog.svelte') : undefined;
</script>

{#if catalog}
	{#await catalog then { default: AvatarCatalog }}
		<AvatarCatalog />
	{/await}
{/if}
