<script lang="ts">
	import type { Snippet } from 'svelte';
	import { X } from 'lucide-svelte';
	import type { FileInfo } from '#lib/api/files.js';
	import { ACTION_LABELS, quickLookAction } from '#lib/quickLook/content.js';
	import GlassButton from './GlassButton.svelte';
	import QuickLookStrip from './QuickLookStrip.svelte';

	let {
		file,
		items,
		index,
		facts,
		width,
		native,
		frosted,
		shown,
		onhover,
		onfocus,
		onselect,
		onact,
		onclose,
		controls = $bindable(0),
		children
	}: {
		file: FileInfo;
		items: FileInfo[];
		index: number;
		facts: string;
		width: number;
		native: boolean;
		/** Over a picture the band is frosted glass across its width; over the rest, a plain shade. */
		frosted: { left: number; width: number } | null;
		shown: boolean;
		onhover: (hovered: boolean) => void;
		/** Whether a control in the band has the keyboard. */
		onfocus: (focused: boolean) => void;
		onselect: (item: FileInfo) => void;
		onact: () => void;
		onclose: () => void;
		/** The height of the controls and strip, below the fade, measured. */
		controls?: number;
		children: Snippet;
	} = $props();

	/** The soft edge above the band. */
	const FADE = 72;
	const PAD_X = 24;
</script>

<div
	class={[
		'absolute inset-x-0 bottom-0 transition-opacity duration-[220ms] ease-in-out',
		shown ? 'opacity-100' : 'pointer-events-none opacity-0'
	]}
	style:padding-top="{FADE}px"
	role="toolbar"
	tabindex="-1"
	aria-label="Quick Look controls"
	onpointerenter={() => onhover(true)}
	onpointerleave={() => onhover(false)}
	onfocusin={() => onfocus(true)}
	onfocusout={(event) => {
		const next = event.relatedTarget;
		if (!(next instanceof Node) || !event.currentTarget.contains(next)) onfocus(false);
	}}
>
	{#if frosted}
		<div
			class="absolute inset-y-0 backdrop-blur-2xl backdrop-saturate-150"
			style:left="{frosted.left}px"
			style:width="{frosted.width}px"
			style:mask-image="linear-gradient(to bottom, transparent, black {FADE}px)"
		></div>
	{/if}
	<div
		class="absolute inset-0"
		style:background="linear-gradient(to bottom, transparent, rgb(0 0 0 / {frosted ? 0.5 : 0.8}) {FADE}px)"
	></div>
	<div
		class="relative flex flex-col gap-2.5 py-3.5"
		style:padding-inline="{PAD_X}px"
		bind:clientHeight={controls}
	>
		<!-- Narrow windows give the controls a row of their own under the name and actions. -->
		<div
			class="grid grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-4 max-md:grid-cols-[minmax(0,1fr)_auto] max-md:gap-y-2 md:h-9"
		>
			<div class="flex max-w-[340px] min-w-0 flex-col">
				<span class="truncate text-[13px] font-medium text-white/95" title={file.name}>
					{file.name}
				</span>
				<span class="truncate text-[11px] text-white/60">{facts}</span>
			</div>
			<div
				class="flex min-w-0 items-center justify-center gap-1.5 text-xs text-white/80 max-md:order-last max-md:col-span-2"
			>
				{@render children()}
			</div>
			<div class="flex items-center justify-end gap-2.5">
				<GlassButton title={ACTION_LABELS[quickLookAction(file, native)]} words onclick={onact}>
					{ACTION_LABELS[quickLookAction(file, native)]}
				</GlassButton>
				<GlassButton title="Close" onclick={onclose}>
					<X size={18} />
				</GlassButton>
			</div>
		</div>
		<QuickLookStrip {items} current={index} width={width - PAD_X * 2} {onselect} />
	</div>
</div>
