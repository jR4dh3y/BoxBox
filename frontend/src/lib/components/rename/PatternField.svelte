<script lang="ts">
	/**
	 * One field where literal text and tokens sit together. Each run of text is its own input,
	 * sized to its text, so the caret moves across tokens as in a single line of text.
	 */
	import { onMount, tick } from 'svelte';
	import type { Measure } from '#lib/browse/tileLabel.js';
	import type { BulkRename } from '#lib/rename/bulkRename.svelte.js';
	import { tokenLabel, type NamedItem } from '#lib/rename/pattern.js';
	import { canvasMeasure } from '#lib/utils/textMeasure.js';

	let {
		bulk,
		sample,
		onToken
	}: {
		bulk: BulkRename;
		/** The first item, whose values the tokens show. */
		sample: NamedItem | undefined;
		/** A token was chosen, at `index`, from its chip under `anchor`. */
		onToken: (index: number, anchor: DOMRect) => void;
	} = $props();

	let field = $state<HTMLDivElement | null>(null);
	let measure = $state.raw<Measure | null>(null);
	onMount(() => {
		let live = true;
		void document.fonts.ready.then(() => {
			if (live && field) measure = canvasMeasure(`13px ${getComputedStyle(field).fontFamily}`);
		});
		return () => {
			live = false;
		};
	});

	const width = (text: string) => Math.ceil(measure?.(text).width ?? text.length * 7) + 2;
	const last = $derived(bulk.pattern.length - 1);

	function input(index: number): HTMLInputElement | null {
		return field?.querySelector<HTMLInputElement>(`input[data-part="${index}"]`) ?? null;
	}

	/** Puts the caret where the pattern says, after a token went in or out. */
	export async function focusCaret() {
		await tick();
		const { part, offset } = bulk.caret;
		const target = input(part);
		target?.focus();
		target?.setSelectionRange(offset, offset);
	}

	/** Where the chip of the token at `index` is drawn, for its settings to open beside it. */
	export function chipBounds(index: number): DOMRect | undefined {
		return field?.querySelector(`button[data-part="${index}"]`)?.getBoundingClientRect();
	}

	function remember(index: number, node: HTMLInputElement) {
		bulk.moveCaret({ part: index, offset: node.selectionStart ?? node.value.length });
	}

	function keydown(index: number, event: KeyboardEvent & { currentTarget: HTMLInputElement }) {
		const node = event.currentTarget;
		const start = node.selectionStart ?? 0;
		const end = node.selectionEnd ?? 0;
		const atStart = start === 0 && end === 0;
		const atEnd = start === node.value.length && end === node.value.length;
		if (event.key === 'Backspace' && atStart && index > 0) {
			event.preventDefault();
			bulk.remove(index - 1);
			void focusCaret();
		} else if (event.key === 'Delete' && atEnd && index < last) {
			event.preventDefault();
			bulk.remove(index + 1);
			void focusCaret();
		} else if (event.key === 'ArrowLeft' && atStart && index > 0) {
			event.preventDefault();
			const previous = input(index - 2);
			previous?.focus();
			previous?.setSelectionRange(previous.value.length, previous.value.length);
		} else if (event.key === 'ArrowRight' && atEnd && index < last) {
			event.preventDefault();
			const next = input(index + 2);
			next?.focus();
			next?.setSelectionRange(0, 0);
		}
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
	bind:this={field}
	class="flex min-h-9 cursor-text flex-wrap items-center gap-y-1 rounded border border-border-primary bg-surface-primary px-2 py-1 text-[13px] text-text-primary focus-within:border-border-focus"
	onclick={(event) => {
		if (event.target === event.currentTarget) input(last)?.focus();
	}}
>
	{#each bulk.pattern as part, index (index)}
		{#if part.kind === 'text'}
			<input
				data-part={index}
				data-initial-focus={index === 2 ? true : undefined}
				value={part.text}
				aria-label="Name pattern"
				spellcheck="false"
				autocomplete="off"
				class="h-6 min-w-[2px] border-0 bg-transparent p-0 text-[13px] text-text-primary outline-none {index ===
				last
					? 'flex-1'
					: ''}"
				style:width="{width(part.text)}px"
				oninput={(event) => {
					const node = event.currentTarget;
					bulk.type(index, node.value, node.selectionStart ?? node.value.length);
				}}
				onkeydown={(event) => keydown(index, event)}
				onkeyup={(event) => remember(index, event.currentTarget)}
				onclick={(event) => remember(index, event.currentTarget)}
				onfocus={(event) => remember(index, event.currentTarget)}
			/>
		{:else}
			<button
				type="button"
				data-part={index}
				class="mx-px inline-flex h-6 shrink-0 cursor-pointer items-center rounded-[3px] bg-selection px-1.5 text-xs whitespace-nowrap text-text-primary hover:bg-selection-hover focus-visible:outline-2 focus-visible:outline-accent"
				onclick={(event) => onToken(index, event.currentTarget.getBoundingClientRect())}
			>
				{tokenLabel(part, sample)}
			</button>
		{/if}
	{/each}
</div>
