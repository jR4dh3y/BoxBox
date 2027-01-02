<script lang="ts">
	import type { Snippet } from 'svelte';
	import { TriangleAlert, type Icon } from 'lucide-svelte';

	let {
		icon: Glyph = TriangleAlert,
		message,
		error = false,
		children
	}: {
		icon?: typeof Icon;
		message: string;
		error?: boolean;
		children?: Snippet;
	} = $props();
</script>

<div role={error ? 'alert' : undefined} class="pane-message">
	<span
		class="pane-message-icon {error ? 'bg-danger/10 text-danger' : 'bg-accent/10 text-accent-icon'}"
	>
		<Glyph size={26} strokeWidth={1.7} />
	</span>
	<span class="max-w-full [overflow-wrap:anywhere]">{message}</span>
	{@render children?.()}
</div>
