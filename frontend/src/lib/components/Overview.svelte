<script lang="ts">
	/** The Overview: shows the server's drives cleanly without an inline onboarding banner. */
	import type { ComponentProps } from 'svelte';
	import DrivesView from './DrivesView.svelte';

	let drives: ComponentProps<typeof DrivesView> = $props();
</script>

<div class="h-full overflow-auto outline-none" tabindex="-1">
	<DrivesView {...drives} />
</div>
