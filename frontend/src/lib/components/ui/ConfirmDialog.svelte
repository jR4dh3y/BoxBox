<script lang="ts">
	import { onMount } from 'svelte';
	import Button from './Button.svelte';

	let {
		question,
		action,
		message,
		oncancel,
		onconfirm
	}: {
		question: string;
		action: string;
		message?: string;
		oncancel: () => void;
		onconfirm: () => void;
	} = $props();

	let dialog: HTMLDialogElement;
	const title = $props.id();
	onMount(() => dialog.showModal());
</script>

<dialog
	bind:this={dialog}
	aria-labelledby={title}
	class="m-auto w-[min(24rem,calc(100vw-2rem))] rounded-xl border border-border-primary bg-surface-secondary p-4 text-text-primary shadow-2xl backdrop:bg-black/55"
	onclose={() => (dialog.returnValue === 'confirm' ? onconfirm() : oncancel())}
	onkeydown={(event) => event.stopPropagation()}
>
	<h2 id={title} class="text-sm font-medium [overflow-wrap:anywhere]">{question}</h2>
	{#if message}<p class="mt-2 text-[13px] text-text-secondary">{message}</p>{/if}
	<div class="mt-4 flex flex-wrap justify-end gap-2">
		<Button variant="secondary" onclick={() => dialog.close()}>Cancel</Button>
		<Button variant="danger" onclick={() => dialog.close('confirm')}>{action}</Button>
	</div>
</dialog>
