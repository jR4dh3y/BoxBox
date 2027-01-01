<script lang="ts">
	/** Reload retries failed module downloads because browsers can cache failed imports. */
	let {
		label,
		onClose,
		inline = false
	}: { label: string; onClose?: () => void; inline?: boolean } = $props();
</script>

<div
	role="alert"
	class="{inline
		? 'm-4'
		: 'fixed top-4 left-1/2 z-[110] w-max max-w-[calc(100%-2rem)] -translate-x-1/2'} pointer-events-auto flex flex-wrap items-center gap-3 rounded-xl border border-border-primary bg-surface-secondary px-4 py-3 text-sm shadow-lg"
>
	<span class="min-w-0 grow basis-48">
		Could not load the {label}. Check your connection, then reload.
	</span>
	<button
		type="button"
		class="app-button"
		data-variant="primary"
		data-size="sm"
		onclick={() => window.location.reload()}
	>
		Reload
	</button>
	{#if onClose}
		<button
			type="button"
			class="app-button"
			data-variant="secondary"
			data-size="sm"
			onclick={onClose}
		>
			Close
		</button>
	{/if}
</div>
