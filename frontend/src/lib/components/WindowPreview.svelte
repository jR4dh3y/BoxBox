<script lang="ts">
	import type { ViewMode } from '#lib/types/files.js';

	let { compact, view }: { compact: boolean; view: ViewMode } = $props();
</script>

<span
	class="flex h-[78%] overflow-hidden rounded-t-lg border border-b-0 border-white/10 bg-surface-secondary shadow-xl {compact
		? 'w-[80%] sm:w-[72%]'
		: 'w-[68%] sm:w-[54%]'}"
>
	<span
		class="flex w-[23%] flex-col bg-surface-primary px-[5%] {compact
			? 'gap-2 pt-3'
			: 'gap-2.5 pt-4'}"
	>
		<span class="mb-1 h-1 rounded bg-text-muted/30"></span>
		<span class="h-1 rounded bg-accent"></span>
		<span class="h-1 rounded bg-text-muted/30"></span>
		<span class="h-1 rounded bg-text-muted/30"></span>
	</span>
	<span
		class="grid flex-1 content-center px-[7%] {compact
			? 'gap-1.5 sm:gap-2'
			: 'gap-2.5 sm:gap-3'} {view === 'list' ? 'grid-cols-1' : 'grid-cols-3'}"
	>
		{#each Array(view === 'list' ? 3 : 6).keys() as i (i)}
			<span class="flex items-center justify-center gap-2">
				<svg
					viewBox="0 0 24 20"
					class="text-accent {view === 'list'
						? compact
							? 'w-3 sm:w-4'
							: 'w-4 sm:w-5'
						: 'w-4 sm:w-6'}"
					fill="currentColor"
				>
					<path d="M1 4Q1 1 4 1H9L12 4H20Q23 4 23 7V16H1Z" opacity=".6" />
					<path d="M1 7H23V16Q23 19 20 19H4Q1 19 1 16Z" />
					<path d="M1 7H23V9H1Z" fill="white" opacity=".32" />
				</svg>
				{#if view === 'list'}
					<span class="h-1 flex-1 rounded bg-text-muted/40 sm:h-1.5"></span>
				{/if}
			</span>
		{/each}
	</span>
</span>
