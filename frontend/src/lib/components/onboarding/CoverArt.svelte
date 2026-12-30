<script lang="ts">
	import type { Cover } from '#lib/api/profile.js';
	import { initialPattern } from '#lib/settings/emojiCover.js';
	import EmojiPattern from './EmojiPattern.svelte';

	let { cover }: { cover: Cover } = $props();
</script>

{#if cover.kind === 'photo'}
	<img src={cover.image} alt="" class="size-full object-cover motion-safe:animate-fade-in" />
{:else if cover.kind === 'emoji'}
	<EmojiPattern {cover} />
{:else}
	<EmojiPattern cover={initialPattern} />
{/if}
