<script lang="ts">
	import { avatarPresets } from '#lib/onboarding/avatar.js';
	import PersonAvatar from './PersonAvatar.svelte';

	let {
		selected,
		size = 38,
		columns = 'grid-cols-6',
		disabled = false,
		onselect
	}: {
		selected: string;
		size?: number;
		columns?: string;
		disabled?: boolean;
		onselect: (id: string) => void;
	} = $props();
</script>

<div class="grid {columns} gap-1.5" role="group" aria-label="Avatar">
	{#each avatarPresets as preset (preset.id)}
		<button
			type="button"
			{disabled}
			title={preset.label}
			aria-label={`Use ${preset.label} avatar`}
			aria-pressed={selected === preset.id}
			class="grid cursor-pointer place-items-center rounded-xl p-1 transition-colors hover:bg-surface-elevated focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none disabled:pointer-events-none disabled:opacity-50 aria-pressed:bg-surface-elevated aria-pressed:ring-2 aria-pressed:ring-accent"
			onclick={() => onselect(preset.id)}
		>
			<PersonAvatar name={preset.id} avatar={preset.id} {size} />
		</button>
	{/each}
</div>
