<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		variant?: 'primary' | 'secondary' | 'tonal' | 'ghost' | 'danger';
		size?: 'sm' | 'md' | 'lg' | 'icon';
		disabled?: boolean;
		type?: 'button' | 'submit' | 'reset';
		title?: string;
		label?: string;
		children: Snippet;
		onclick?: (e: MouseEvent) => void;
	}

	let {
		variant = 'primary',
		size = 'md',
		disabled = false,
		type = 'button',
		title,
		label,
		children,
		onclick
	}: Props = $props();
</script>

<button
	{type}
	class="app-button"
	data-variant={variant}
	data-size={size}
	{disabled}
	{title}
	aria-label={label}
	{onclick}
>
	{@render children()}
</button>
