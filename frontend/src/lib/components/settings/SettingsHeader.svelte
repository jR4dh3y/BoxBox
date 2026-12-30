<script module lang="ts">
	export const SETTINGS_CLOSE = Symbol('settings-close');
</script>

<script lang="ts">
	import { getContext } from 'svelte';
	import { X } from 'lucide-svelte';

	let { title }: { title: string } = $props();
	const onclose = getContext<(() => void) | undefined>(SETTINGS_CLOSE);
</script>

<header class="hidden shrink-0 items-center justify-between gap-3 px-8 pt-6 pb-4 sm:flex lg:px-11">
	<h3 class="m-0 truncate text-xl font-semibold tracking-tight text-text-primary">{title}</h3>
	{#if onclose}
		<button
			type="button"
			aria-label="Close"
			onclick={onclose}
			class="grid size-8 shrink-0 cursor-pointer place-items-center rounded-full bg-surface-primary text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
		>
			<X size={16} />
		</button>
	{/if}
</header>
