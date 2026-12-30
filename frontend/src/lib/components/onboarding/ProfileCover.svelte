<script lang="ts">
	import type { Snippet } from 'svelte';
	import { Pencil } from 'lucide-svelte';
	import type { ProfileArt } from '#lib/api/profile.js';
	import PersonAvatar from './PersonAvatar.svelte';
	import CoverArt from './CoverArt.svelte';

	let {
		name,
		avatar,
		centered = false,
		loading = false,
		art,
		photoAction,
		onedit
	}: {
		name: string;
		avatar?: string;
		centered?: boolean;
		loading?: boolean;
		art?: ProfileArt;
		photoAction?: Snippet;
		onedit?: () => void;
	} = $props();
</script>

<div class="relative mb-10">
	<div
		class="overflow-hidden rounded-2xl bg-surface-primary {centered
			? 'h-24'
			: photoAction
				? 'h-32 sm:h-48 [@media(max-height:700px)]:h-24'
				: 'h-32 sm:h-36'}"
	>
		{#if !loading}
			<CoverArt cover={art?.cover ?? { kind: 'default' }} />
		{/if}
	</div>
	<div
		class="absolute -bottom-8 flex rounded-full border-4 border-surface-secondary bg-surface-secondary {centered
			? 'left-1/2 -translate-x-1/2'
			: 'left-3'}"
	>
		{#key avatar}<PersonAvatar {name} {avatar} photo={art?.photo} size={centered ? 84 : 76} />{/key}
		{@render photoAction?.()}
	</div>
	{#if onedit && art}
		<button
			type="button"
			class="absolute right-3 bottom-3 inline-flex min-h-8 cursor-pointer items-center gap-1.5 rounded-full bg-black/65 px-3 text-xs font-medium text-white backdrop-blur-sm transition-colors hover:bg-black/85"
			onclick={onedit}
		>
			<Pencil size={13} /> Edit profile
		</button>
	{/if}
</div>
