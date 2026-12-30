<script lang="ts">
	import { Check, RefreshCw } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/index.js';

	let {
		onrescan,
		disabled = false,
		variant = 'secondary'
	}: {
		onrescan: () => Promise<boolean>;
		disabled?: boolean;
		variant?: 'ghost' | 'secondary';
	} = $props();
	let state = $state<'idle' | 'busy' | 'done'>('idle');

	async function scan() {
		if (state === 'busy') return;
		state = 'busy';
		state = (await onrescan()) ? 'done' : 'idle';
	}

	$effect(() => {
		if (state !== 'done') return;
		const timer = setTimeout(() => (state = 'idle'), 1600);
		return () => clearTimeout(timer);
	});
</script>

<Button {variant} size="sm" disabled={disabled || state === 'busy'} onclick={scan}>
	{#if state === 'done'}
		<Check size={14} class="text-success motion-safe:animate-pop-in" />
	{:else}
		<RefreshCw size={14} class={state === 'busy' ? 'motion-safe:animate-spin' : ''} />
	{/if}
	<span aria-live="polite" class="inline-block min-w-12">
		{state === 'done' ? 'Scanned' : 'Rescan'}
	</span>
</Button>
