<script lang="ts">
	import type { ViewMode } from '#lib/types/files.js';
	let { mode }: { mode: ViewMode } = $props();
</script>

<span
	aria-hidden="true"
	class="mx-auto mb-2 flex h-24 w-full items-end justify-center overflow-hidden rounded-lg bg-[url('/alpine.svg')] bg-cover bg-center sm:h-32"
>
	<span
		class="flex h-[78%] w-[80%] overflow-hidden rounded-t-lg border border-b-0 border-white/10 bg-surface-secondary shadow-xl sm:w-[72%]"
	>
		<span class="flex w-[23%] flex-col gap-2 bg-surface-primary px-[5%] pt-3">
			<span class="mb-1 h-1 rounded bg-text-muted/30"></span>
			<span class="h-1 rounded bg-accent"></span>
			<span class="h-1 rounded bg-text-muted/30"></span>
			<span class="h-1 rounded bg-text-muted/30"></span>
		</span>
		<span
			class="grid flex-1 content-center gap-1.5 px-[7%] sm:gap-2 {mode === 'list'
				? 'grid-cols-1'
				: 'grid-cols-3'}"
		>
			{#each Array(mode === 'list' ? 3 : 6).keys() as i (i)}
				<span class="file flex items-center justify-center gap-2" style:--delay={i * 45 + 'ms'}>
					<svg
						viewBox="0 0 24 20"
						class="text-accent {mode === 'list' ? 'w-3 sm:w-4' : 'w-4 sm:w-6'}"
						fill="currentColor"
					>
						<path d="M1 4Q1 1 4 1H9L12 4H20Q23 4 23 7V16H1Z" opacity=".6" />
						<path d="M1 7H23V16Q23 19 20 19H4Q1 19 1 16Z" />
						<path d="M1 7H23V9H1Z" fill="white" opacity=".32" />
					</svg>
					{#if mode === 'list'}<span class="h-1 flex-1 rounded bg-text-muted/40 sm:h-1.5"
						></span>{/if}
				</span>
			{/each}
		</span>
	</span>
</span>

<style>
	@media (prefers-reduced-motion: no-preference) {
		:global(button:is(:hover, :focus-visible)) .file {
			animation: arrange 0.55s cubic-bezier(0.2, 0.75, 0.3, 1) var(--delay) both;
		}
		@keyframes arrange {
			0%,
			100% {
				transform: translateY(0);
			}
			30% {
				transform: translateY(6px) scale(0.78);
				opacity: 0.35;
			}
			68% {
				transform: translateY(-3px) scale(1.06);
			}
		}
	}
</style>
