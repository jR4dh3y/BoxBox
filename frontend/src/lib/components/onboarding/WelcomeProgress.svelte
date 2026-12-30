<script lang="ts">
	let { current, total }: { current: number; total: number } = $props();
</script>

<div
	class="welcome-progress"
	role="progressbar"
	aria-label="Setup"
	aria-valuenow={current}
	aria-valuemin="1"
	aria-valuemax={total}
>
	{#each Array(total).keys() as i (i)}
		<span class:complete={i < current - 1} class:current={i === current - 1}></span>
	{/each}
</div>
