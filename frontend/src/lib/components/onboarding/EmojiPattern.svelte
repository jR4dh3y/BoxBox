<script module lang="ts">
	import {
		Apple,
		Cat,
		Cherry,
		Cloud,
		Clover,
		Dog,
		Flower2,
		Heart,
		Moon,
		Music,
		Rainbow,
		Rocket,
		Sparkles,
		Sun,
		Zap
	} from 'lucide-svelte';
	const drawings = new Map([
		['✨', Sparkles],
		['🌙', Moon],
		['🚀', Rocket],
		['☀️', Sun],
		['☁️', Cloud],
		['⚡', Zap],
		['🌈', Rainbow],
		['🌸', Flower2],
		['🍀', Clover],
		['🍒', Cherry],
		['🍎', Apple],
		['🐱', Cat],
		['🐶', Dog],
		['❤️', Heart],
		['🎵', Music]
	]);
	let nextPatternId = 0;
	const createPatternId = () => `ep-${++nextPatternId}`;
</script>

<script lang="ts">
	import { palette, patternTile } from '#lib/settings/emojiCover.js';
	import type { EmojiCover } from '#lib/api/profile.js';

	let { cover, thumbnail = false }: { cover: EmojiCover; thumbnail?: boolean } = $props();
	const id = createPatternId();
	const tile = $derived(patternTile(cover));
</script>

<svg
	class="size-full"
	aria-hidden="true"
	data-tone={cover.color}
	style:--hue={palette[cover.color].hue}
>
	<defs>
		{#each cover.emoji as glyph, index (index)}
			{@const Drawing = drawings.get(glyph)}
			<g id="{id}-{index}">
				{#if glyph === '🪐' && cover.color !== 'original'}
					<g
						transform="rotate(-28)"
						fill="none"
						stroke="currentColor"
						stroke-width="1.45"
						stroke-linecap="round"
					>
						<circle r="7.7" />
						<path d="M-7-2.2 C-17 0 -10 3 0 3 S17 0 7-2.2 M-3-4.5Q-1-6 1-5.5" />
					</g>
				{:else if Drawing && cover.color !== 'original'}
					<g transform="translate(-12 -12)"><Drawing size={24} strokeWidth={1.5} /></g>
				{:else}
					<text text-anchor="middle" dominant-baseline="central" font-size="21">{glyph}</text>
				{/if}
			</g>
		{/each}
		<pattern
			{id}
			patternUnits="userSpaceOnUse"
			width={tile.width}
			height={tile.height}
			patternTransform={thumbnail ? 'scale(.34)' : undefined}
		>
			{#each tile.cells as cell, i (i)}
				<use
					href="#{id}-{cover.emoji.indexOf(cell.emoji)}"
					transform="translate({cell.x} {cell.y}) rotate({cell.rotation}) scale({cell.size / 24})"
				/>
			{/each}
		</pattern>
	</defs>
	<rect width="100%" height="100%" fill="url(#{id})" />
</svg>

<style>
	svg {
		color: oklch(from var(--hue) 0.47 0.12 h);
		background: linear-gradient(
			115deg,
			oklch(from var(--hue) 0.93 0.055 calc(h - 12)),
			oklch(from var(--hue) 0.835 0.105 calc(h + 12))
		);
	}
	svg[data-tone='night'],
	svg[data-tone='original'] {
		color: oklch(from var(--hue) 0.83 0.1 h);
		background: linear-gradient(
			115deg,
			oklch(from var(--hue) 0.26 0.08 h),
			oklch(from var(--hue) 0.41 0.12 calc(h + 15))
		);
	}
	svg:not([data-tone='original']) rect {
		opacity: 0.82;
		mix-blend-mode: luminosity;
	}
	@media (prefers-reduced-motion: no-preference) {
		use {
			transition: transform 150ms ease-out;
		}
	}
</style>
