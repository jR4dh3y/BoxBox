<script lang="ts">
	/** A rested-on sidebar place or favorite: where it is and what it holds, as the desktop app's card. */
	import {
		cardPlacement,
		describeTotals,
		type PlaceHoverState
	} from '#lib/browse/hoverCard.svelte.js';
	import { formatFileSize } from '#lib/utils/format.js';

	let { card }: { card: Extract<PlaceHoverState, { kind: 'shown' }> } = $props();

	const WIDTH = 280;
	let height = $state(0);
	const place = $derived(
		cardPlacement(card, WIDTH, height, { width: window.innerWidth, height: window.innerHeight })
	);
	const rows = $derived.by(() => {
		const list: [string, string][] = [];
		// Only Recent has no location; its files are from many folders, so it has no Size.
		const location = card.card.location;
		if (location !== null) list.push(['Location', location]);
		const facts = card.facts;
		if (facts.kind === 'loading') list.push(['Contains', 'Counting…']);
		else if (facts.kind === 'failed') list.push(['Contains', 'Could not read it']);
		else {
			list.push(['Contains', describeTotals(facts.totals)]);
			if (location !== null) list.push(['Size', formatFileSize(facts.totals.bytes)]);
		}
		return list;
	});
</script>

<div
	class="hover-card pointer-events-none fixed z-[60] flex flex-col gap-2.5 rounded-lg border border-border-primary bg-surface-elevated p-3 text-xs shadow-lg"
	style:width="{WIDTH}px"
	style:left="{place.left}px"
	style:top="{place.top}px"
	bind:clientHeight={height}
	role="tooltip"
>
	<div class="flex items-baseline gap-2">
		<span class="min-w-0 flex-1 truncate text-sm text-text-primary">{card.card.name}</span>
		<span class="max-w-[50%] shrink-0 truncate text-text-muted">{card.card.origin}</span>
	</div>
	<div class="h-px bg-border-secondary"></div>
	<div class="flex flex-col gap-1">
		{#each rows as [label, value] (label)}
			<div class="flex items-start gap-2">
				<span class="w-[76px] shrink-0 text-text-muted">{label}</span>
				<!-- A path wraps rather than hide where it ends, which is what tells two favorites apart. -->
				<span class="min-w-0 flex-1 break-words text-text-primary">{value}</span>
			</div>
		{/each}
	</div>
</div>

<style>
	.hover-card {
		animation: hover-card-enter 140ms cubic-bezier(0.2, 0, 0, 1);
	}
	@keyframes hover-card-enter {
		from {
			opacity: 0;
			transform: translateX(-6px);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.hover-card {
			animation: none;
		}
	}
</style>
