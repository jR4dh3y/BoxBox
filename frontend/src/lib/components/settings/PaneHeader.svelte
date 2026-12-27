<script lang="ts">
	import type { Snippet } from 'svelte';
	import { ArrowLeft } from 'lucide-svelte';
	let {
		title,
		back = 'Account',
		onback,
		children
	}: { title: string; back?: string; onback: () => void; children?: Snippet } = $props();
</script>

<div class="mb-2 flex flex-wrap items-center justify-between gap-3 sm:pr-4">
	<div class="flex min-w-0 items-center gap-3">
		<button
			type="button"
			class="grid size-8 shrink-0 cursor-pointer place-items-center rounded-full bg-surface-elevated text-text-secondary transition-colors hover:text-text-primary"
			aria-label={'Back to ' + back}
			onclick={onback}
		>
			<ArrowLeft size={16} />
		</button>
		<h3 class="truncate text-lg font-semibold tracking-tight sm:text-xl">{title}</h3>
	</div>
	{@render children?.()}
</div>
