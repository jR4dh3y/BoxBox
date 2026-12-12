<script lang="ts">
	/** An item's mark in touch selection: a filled check when picked, an empty ring when not. */
	import { Check } from 'lucide-svelte';

	let { checked, size }: { checked: boolean; size: number } = $props();
</script>

<span
	aria-hidden="true"
	class="flex shrink-0 items-center justify-center rounded-full transition-colors duration-100 {checked
		? 'bg-accent-solid text-white'
		: 'border-2 border-text-muted bg-surface-primary/60'}"
	style:width="{size}px"
	style:height="{size}px"
>
	{#if checked}<Check size={Math.round(size * 0.6)} strokeWidth={3} />{/if}
</span>
