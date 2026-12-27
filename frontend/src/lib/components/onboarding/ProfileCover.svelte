<script lang="ts">
	import PersonAvatar from './PersonAvatar.svelte';
	import { avatarFor } from '#lib/onboarding/avatar.js';

	let {
		name,
		avatar,
		centered = false
	}: { name: string; avatar?: string; centered?: boolean } = $props();
	const face = $derived(avatarFor(name, avatar));
</script>

<div class="relative mb-10">
	<div
		class="h-24 rounded-xl bg-[url('/alpine.svg')] bg-cover bg-center motion-safe:transition-[filter] motion-safe:duration-500"
		style:filter={`hue-rotate(${face.hue}deg)`}
		aria-hidden="true"
	></div>
	<div
		class="absolute -bottom-8 flex rounded-full border-4 border-surface-secondary bg-surface-secondary {centered
			? 'left-1/2 -translate-x-1/2'
			: 'left-3'}"
	>
		{#key face.id}<PersonAvatar {name} avatar={face.id} size={centered ? 84 : 68} />{/key}
	</div>
</div>
