<script lang="ts">
	import { Button, Modal } from '#lib/components/ui/index.js';

	interface Props {
		name: string;
		copy: string;
		choose: (choice: 'skip' | 'keep' | 'cancel') => void;
	}

	let { name, copy, choose }: Props = $props();
</script>

<Modal open title="Name already taken" closeOnBackdrop={false} onclose={() => choose('cancel')}>
	<p class="break-words">“{name}” already exists. Keep both to save this item as “{copy}”.</p>
	{#snippet footer()}
		<Button onclick={() => choose('cancel')}>Cancel remaining</Button>
		<Button onclick={() => choose('skip')}>Skip</Button>
		<Button variant="primary" onclick={() => choose('keep')}>Keep both</Button>
	{/snippet}
</Modal>
