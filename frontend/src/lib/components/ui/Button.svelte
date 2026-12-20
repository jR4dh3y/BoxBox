<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
		size?: 'sm' | 'md' | 'lg' | 'icon';
		disabled?: boolean;
		type?: 'button' | 'submit' | 'reset';
		title?: string;
		children: Snippet;
		onclick?: (e: MouseEvent) => void;
	}

	let {
		variant = 'primary',
		size = 'md',
		disabled = false,
		type = 'button',
		title,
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
	{onclick}
>
	{@render children()}
</button>
