<script lang="ts">
	/** A paired server that cannot be reached, with the way to its connection. */
	let { message, onconnections }: { message: string; onconnections: () => void } = $props();
</script>

<div class="space-y-3 p-6 text-sm text-text-secondary">
	<p>{message}</p>
	<button
		type="button"
		class="app-button"
		data-variant="primary"
		data-size="md"
		onclick={onconnections}
	>
		Open Connections
	</button>
</div>
