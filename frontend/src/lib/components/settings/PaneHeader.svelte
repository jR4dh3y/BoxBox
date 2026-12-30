<script lang="ts">
	import { getContext, type Snippet } from 'svelte';
	import { ArrowLeft, X } from 'lucide-svelte';
	import { SETTINGS_CLOSE } from './SettingsHeader.svelte';

	let {
		title,
		back = 'Account',
		onback,
		children
	}: { title: string; back?: string; onback: () => void; children?: Snippet } = $props();
	const onclose = getContext<(() => void) | undefined>(SETTINGS_CLOSE);
</script>

<header
	class="sticky top-0 z-10 -mx-4 mb-2 flex items-center justify-between gap-3 bg-surface-secondary px-4 pt-4 pb-3 sm:-mx-8 sm:px-8 sm:pt-6 sm:pb-4 lg:-mx-11 lg:px-11"
>
	<div class="flex min-w-0 items-center gap-3">
		<button
			type="button"
			class="grid size-8 shrink-0 cursor-pointer place-items-center rounded-full bg-surface-primary text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
			aria-label={'Back to ' + back}
			onclick={onback}
		>
			<ArrowLeft size={16} />
		</button>
		<h3 class="m-0 truncate text-lg font-semibold tracking-tight text-text-primary sm:text-xl">
			{title}
		</h3>
	</div>
	<div class="flex shrink-0 items-center gap-2">
		{@render children?.()}
		{#if onclose}
			<button
				type="button"
				aria-label="Close"
				onclick={onclose}
				class="hidden size-8 shrink-0 cursor-pointer place-items-center rounded-full bg-surface-primary text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary sm:grid"
			>
				<X size={16} />
			</button>
		{/if}
	</div>
</header>
