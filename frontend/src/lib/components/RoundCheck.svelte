<script lang="ts">
	/** An item's mark in touch selection: a filled check when picked, an empty ring when not. */
	let { checked, size }: { checked: boolean; size: number } = $props();
</script>

<span
	aria-hidden="true"
	class="flex shrink-0 items-center justify-center rounded-full {checked
		? 'bg-accent-solid'
		: 'border-2 border-text-muted bg-surface-primary/60'}"
	style:width="{size}px"
	style:height="{size}px"
>
	{#if checked}
		<!-- Drawn with borders, so the mark needs no icon. -->
		<span class="mb-[12%] h-[45%] w-[25%] rotate-45 border-r-2 border-b-2 border-white"></span>
	{/if}
</span>
