<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		title,
		onclick,
		disabled = false,
		pressed = false,
		words = false,
		children
	}: {
		title: string;
		onclick: () => void;
		disabled?: boolean;
		/** A toggle that is on, such as wrap. */
		pressed?: boolean;
		/** A pill with words rather than a square glyph. */
		words?: boolean;
		children: Snippet;
	} = $props();
</script>

<button
	type="button"
	{title}
	aria-label={title}
	aria-pressed={pressed || undefined}
	{disabled}
	{onclick}
	class={[
		'flex h-[30px] shrink-0 cursor-pointer items-center justify-center rounded-md border-none text-xs font-medium text-white transition-colors duration-100 active:opacity-70 disabled:cursor-default disabled:opacity-35',
		words
			? 'bg-white/14 px-3 hover:bg-white/24 disabled:hover:bg-white/14'
			: 'w-[30px] bg-transparent hover:bg-white/14 disabled:hover:bg-transparent',
		pressed && 'bg-white/16'
	]}
>
	{@render children()}
</button>
