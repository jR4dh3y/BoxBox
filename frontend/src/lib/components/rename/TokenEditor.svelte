<script lang="ts">
	/** A token's settings, beside its chip: the number's start, the date's format and so on. */
	import { onMount } from 'svelte';
	import { Button, Input, Select, Toggle } from '#lib/components/ui/index.js';
	import ChoiceStrip from '../ui/ChoiceStrip.svelte';
	import {
		CASE_MODES,
		DATE_FORMATS,
		formatClock,
		itemClock,
		type NamedItem,
		type Token
	} from '#lib/rename/pattern.js';

	let {
		token,
		anchor,
		sample,
		onchange,
		onremove,
		onclose
	}: {
		token: Token;
		anchor: DOMRect;
		sample: NamedItem | undefined;
		onchange: (token: Token) => void;
		onremove: () => void;
		onclose: () => void;
	} = $props();

	let panel = $state<HTMLDivElement | null>(null);
	let panelWidth = $state(0);
	let viewportWidth = $state(0);
	const left = $derived(Math.max(8, Math.min(anchor.left, viewportWidth - panelWidth - 8)));

	onMount(() => {
		panel?.querySelector<HTMLElement>('input, select, button')?.focus();
		const away = (event: PointerEvent) => {
			if (event.target instanceof Node && !panel?.contains(event.target)) onclose();
		};
		// The press that opened the panel is over by the time this listens.
		const timer = setTimeout(() => window.addEventListener('pointerdown', away, true));
		return () => {
			clearTimeout(timer);
			window.removeEventListener('pointerdown', away, true);
		};
	});

	/** A whole number typed in a field, or the old one while the field is not one. */
	function whole(value: string, old: number, min: number): number {
		const number = Number.parseInt(value, 10);
		return Number.isFinite(number) ? Math.max(min, number) : old;
	}

	const sampleClock = $derived(
		token.kind === 'date' && sample ? itemClock(sample, token.source) : null
	);
</script>

<svelte:window bind:innerWidth={viewportWidth} />

<div
	bind:this={panel}
	bind:clientWidth={panelWidth}
	class="fixed z-[60] flex w-72 max-w-[calc(100vw-16px)] flex-col gap-3 rounded-xl border border-white/10 bg-surface-tertiary p-3 text-[13px] text-text-secondary shadow-xl motion-safe:animate-pop-in"
	style:left="{left}px"
	style:top="{anchor.bottom + 6}px"
	role="dialog"
	aria-label="Token"
	tabindex="-1"
	onkeydown={(event) => {
		// Escape closes the panel, not the dialog under it.
		if (event.key === 'Escape') {
			event.stopPropagation();
			onclose();
		}
	}}
>
	{#if token.kind === 'number'}
		{@const number = token}
		<div class="grid grid-cols-3 gap-2">
			<label class="flex flex-col gap-1.5">
				<span>Start</span>
				<Input
					type="number"
					value={String(number.start)}
					oninput={(event) => {
						if (event.currentTarget instanceof HTMLInputElement)
							onchange({
								...number,
								start: whole(event.currentTarget.value, number.start, -1_000_000)
							});
					}}
				/>
			</label>
			<label class="flex flex-col gap-1.5">
				<span>Step</span>
				<Input
					type="number"
					value={String(number.step)}
					oninput={(event) => {
						if (event.currentTarget instanceof HTMLInputElement)
							onchange({ ...number, step: whole(event.currentTarget.value, number.step, -1000) });
					}}
				/>
			</label>
			<label class="flex flex-col gap-1.5">
				<span>Digits</span>
				<Input
					type="number"
					value={String(number.digits)}
					oninput={(event) => {
						if (event.currentTarget instanceof HTMLInputElement)
							onchange({
								...number,
								digits: Math.min(9, whole(event.currentTarget.value, number.digits, 1))
							});
					}}
				/>
			</label>
		</div>
	{:else if token.kind === 'date'}
		{@const date = token}
		<ChoiceStrip
			label="Date"
			options={[
				{ value: 'taken', label: 'Taken' },
				{ value: 'modified', label: 'Modified' }
			]}
			value={date.source}
			onchange={(source) => onchange({ ...date, source })}
		/>
		<Select
			label="Format"
			value={date.format}
			options={DATE_FORMATS.map((format) => ({
				value: format,
				label: sampleClock ? formatClock(sampleClock, format) : format
			}))}
			onchange={(value) => {
				const format = DATE_FORMATS.find((entry) => entry === value);
				if (format) onchange({ ...date, format });
			}}
		/>
	{:else if token.kind === 'replace'}
		{@const rule = token}
		<label class="flex flex-col gap-1.5">
			<span>Find</span>
			<Input
				value={rule.find}
				oninput={(event) => {
					if (event.currentTarget instanceof HTMLInputElement)
						onchange({ ...rule, find: event.currentTarget.value });
				}}
			/>
		</label>
		<label class="flex flex-col gap-1.5">
			<span>Replace with</span>
			<Input
				value={rule.replace}
				oninput={(event) => {
					if (event.currentTarget instanceof HTMLInputElement)
						onchange({ ...rule, replace: event.currentTarget.value });
				}}
			/>
		</label>
		<div class="flex items-center justify-between gap-2 text-text-primary">
			<span>Regular expression</span>
			<Toggle
				checked={rule.regex}
				label="Regular expression"
				showLabel={false}
				onchange={(regex) => onchange({ ...rule, regex })}
			/>
		</div>
	{:else if token.kind === 'case'}
		{@const rule = token}
		<Select
			label="Case"
			value={rule.mode}
			options={CASE_MODES.map(({ value, label }) => ({ value, label }))}
			onchange={(value) => {
				const mode = CASE_MODES.find((entry) => entry.value === value)?.value;
				if (mode) onchange({ ...rule, mode });
			}}
		/>
	{/if}
	<div class="flex justify-end gap-2">
		<Button variant="secondary" size="sm" onclick={onremove}>Remove</Button>
		<Button variant="secondary" size="sm" onclick={onclose}>Done</Button>
	</div>
</div>
