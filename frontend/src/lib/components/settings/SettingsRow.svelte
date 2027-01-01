<script lang="ts">
	import type { Snippet } from 'svelte';

	let { label, children }: { label: string; children: Snippet } = $props();
</script>

<div
	class="flex min-h-11 flex-wrap items-center justify-between gap-x-2 gap-y-2 border-b border-border-secondary py-2 text-[13px] last:border-b-0 sm:min-h-12 sm:text-sm"
>
	<span class="text-text-primary">{label}</span>
	{@render children()}
</div>
