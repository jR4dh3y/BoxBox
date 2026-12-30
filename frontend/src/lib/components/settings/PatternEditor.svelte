<script lang="ts">
	import { Check, Dices, Minus, Plus, X } from 'lucide-svelte';
	import { patternColors, patternLayouts } from '#lib/api/profile.js';
	import { emojiPalette, layoutLabels, palette, splitEmoji } from '#lib/settings/emojiCover.js';
	import type { ProfileDraft } from '#lib/settings/profileDraft.svelte.js';
	import EmojiPattern from '../onboarding/EmojiPattern.svelte';
	import ChoiceStrip from '../ui/ChoiceStrip.svelte';

	let { draft }: { draft: ProfileDraft } = $props();
	const chosen = $derived(splitEmoji(draft.text));
	const busy = $derived(Boolean(draft.busy));
	const tabs = ['Emoji', 'Pattern', 'Color'].map((value) => ({ value, label: value }));
	let tab = $state('Emoji');
</script>

<div class="flex items-center gap-3">
	<div class="min-w-0 flex-1">
		<ChoiceStrip
			label="Edit emoji cover"
			disabled={busy}
			options={tabs}
			value={tab}
			onchange={(v) => (tab = v)}
		/>
	</div>
	<button
		type="button"
		disabled={busy}
		aria-label="Shuffle pattern"
		title="Shuffle pattern"
		onclick={() => draft.shuffle()}
		class="grid size-10 shrink-0 cursor-pointer place-items-center rounded-full bg-accent/15 text-accent-icon hover:bg-accent/25 disabled:pointer-events-none disabled:opacity-50 motion-safe:transition-transform motion-safe:active:rotate-45"
	>
		<Dices size={19} />
	</button>
</div>
<div class="min-h-36 pt-4 sm:pt-5">
	{#if tab === 'Emoji'}
		<div class="motion-safe:animate-fade-in">
			<div
				class="flex items-center gap-2 rounded-2xl bg-surface-primary px-3 focus-within:ring-2 focus-within:ring-accent"
			>
				<input
					id="emoji-text"
					aria-label="Choose up to 6 emoji"
					type="text"
					placeholder="Type or pick emoji"
					autocomplete="off"
					spellcheck="false"
					maxlength="160"
					disabled={busy}
					class="h-11 min-w-0 flex-1 bg-transparent text-xl tracking-[.25em] outline-none placeholder:text-sm placeholder:tracking-normal disabled:opacity-50"
					value={draft.text}
					aria-invalid={draft.invalidEmoji}
					oninput={(event) => draft.setEmoji(event.currentTarget.value)}
				/>
				<span class="text-xs text-text-secondary tabular-nums">{chosen.length} / 6</span>
				<button
					type="button"
					class="grid size-7 cursor-pointer place-items-center rounded-full text-text-secondary hover:bg-white/10 hover:text-text-primary disabled:opacity-30"
					aria-label="Clear"
					title="Clear"
					disabled={busy || !draft.text}
					onclick={() => draft.setEmoji('')}
				>
					<X size={16} />
				</button>
			</div>
			<div class="mt-2 grid grid-cols-8 gap-1" role="group" aria-label="Emoji">
				{#each emojiPalette as glyph (glyph)}
					<button
						type="button"
						class="mx-auto grid h-10 w-full max-w-12 cursor-pointer place-items-center rounded-2xl text-[21px] hover:bg-white/10 disabled:opacity-40 aria-pressed:bg-accent/20 motion-safe:transition-transform motion-safe:active:scale-90"
						aria-pressed={chosen.includes(glyph)}
						disabled={busy || (chosen.length >= 6 && !chosen.includes(glyph))}
						onclick={() => draft.toggleEmoji(glyph)}
					>
						{glyph}
					</button>
				{/each}
			</div>
		</div>
	{:else if tab === 'Pattern'}
		<div class="motion-safe:animate-fade-in">
			<div class="grid grid-cols-4 gap-3" role="group" aria-label="Layout">
				{#each patternLayouts as layout (layout)}
					<button
						type="button"
						disabled={busy}
						class="group flex min-w-0 cursor-pointer flex-col items-center gap-2 text-xs font-medium text-text-secondary disabled:pointer-events-none disabled:opacity-50 aria-pressed:text-text-primary"
						aria-pressed={draft.pattern.layout === layout}
						onclick={() => draft.updatePattern({ layout })}
					>
						<span
							class="block h-14 w-full overflow-hidden rounded-xl outline-offset-2 outline-accent group-hover:brightness-110 group-aria-pressed:outline-2 sm:h-20"
						>
							<EmojiPattern cover={{ ...draft.pattern, layout, size: 5 }} thumbnail />
						</span>
						{layoutLabels[layout]}
					</button>
				{/each}
			</div>
			<div class="mt-3 flex items-center gap-3 text-text-secondary">
				<button
					class="grid size-8 cursor-pointer place-items-center rounded-full bg-surface-elevated disabled:opacity-30"
					type="button"
					aria-label="Smaller emoji"
					disabled={busy || draft.pattern.size === 1}
					onclick={() => draft.updatePattern({ size: draft.pattern.size - 1 })}
				>
					<Minus size={15} />
				</button>
				<input
					aria-label="Emoji size"
					type="range"
					min="1"
					max="9"
					step="1"
					disabled={busy}
					value={draft.pattern.size}
					oninput={(event) => draft.updatePattern({ size: event.currentTarget.valueAsNumber })}
					style:--filled="{(draft.pattern.size - 1) * 12.5}%"
					class="h-8 min-w-0 flex-1 cursor-pointer appearance-none rounded-full outline-accent focus-visible:outline-2 disabled:pointer-events-none disabled:opacity-50"
				/>
				<button
					class="grid size-8 cursor-pointer place-items-center rounded-full bg-surface-elevated disabled:opacity-30"
					type="button"
					aria-label="Larger emoji"
					disabled={busy || draft.pattern.size === 9}
					onclick={() => draft.updatePattern({ size: draft.pattern.size + 1 })}
				>
					<Plus size={15} />
				</button>
			</div>
		</div>
	{:else}
		<div class="motion-safe:animate-fade-in">
			<p class="mb-4 text-center text-sm font-medium">{palette[draft.pattern.color].name}</p>
			<div class="flex justify-evenly gap-1.5" role="group" aria-label="Cover color">
				{#each patternColors as color (color)}
					{@const item = palette[color]}
					<button
						class="swatch grid aspect-square w-full max-w-12 cursor-pointer place-items-center rounded-full text-black/80 outline-offset-3 outline-accent disabled:pointer-events-none disabled:opacity-50 aria-pressed:outline-2 motion-safe:transition-transform motion-safe:hover:scale-105"
						type="button"
						disabled={busy}
						title={item.name}
						aria-label={item.name}
						aria-pressed={draft.pattern.color === color}
						data-tone={color}
						style:--hue={item.hue}
						onclick={() => draft.updatePattern({ color })}
					>
						{#if draft.pattern.color === color}<Check size={18} strokeWidth={2.5} />{/if}
					</button>
				{/each}
			</div>
		</div>
	{/if}
</div>

<style>
	input[type='range'] {
		background: linear-gradient(
				to right,
				var(--color-accent) var(--filled),
				var(--color-surface-elevated) var(--filled)
			)
			center / 100% 8px no-repeat;
	}
	input[type='range']::-webkit-slider-thumb {
		appearance: none;
		width: 12px;
		height: 24px;
		border-radius: 8px;
		background: var(--color-accent);
		box-shadow: 0 0 0 3px var(--color-surface-secondary);
	}
	input[type='range']::-moz-range-thumb {
		width: 12px;
		height: 24px;
		border: 0;
		border-radius: 8px;
		background: var(--color-accent);
		box-shadow: 0 0 0 3px var(--color-surface-secondary);
	}
	.swatch {
		background: linear-gradient(
			130deg,
			oklch(from var(--hue) 0.91 0.06 h) 49%,
			oklch(from var(--hue) 0.72 0.13 h) 50%
		);
	}
	.swatch[data-tone='night'] {
		background: linear-gradient(130deg, #373167 49%, #1c1936 50%);
		color: white;
	}
	.swatch[data-tone='original'] {
		background: conic-gradient(#feabb7, #ffdb8e, #9ce9c7, #92bcff, #c799ee, #feabb7);
	}
</style>
