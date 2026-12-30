<script lang="ts">
	let { current, total }: { current: number; total: number } = $props();
</script>

<div
	class="welcome-progress"
	role="progressbar"
	aria-label="Setup"
	aria-valuenow={current}
	aria-valuemin="0"
	aria-valuemax={total}
>
	{#each Array(total).keys() as i (i)}
		<span class:active={i < current}></span>
	{/each}
</div>
