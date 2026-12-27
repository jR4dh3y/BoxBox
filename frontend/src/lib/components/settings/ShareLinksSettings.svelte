<script lang="ts">
	/**
	 * ShareLinksSettings - every active share link, with copy and revoke.
	 */
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { isRemotePath } from '#lib/api/remotePaths.js';
	import { onMount } from 'svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import ShareLinkList from '#lib/components/ShareLinkList.svelte';
	import type { ShareRecord } from '#lib/api/index.js';
	import { listShares } from '#lib/api/shareManagement.js';

	let shares = $state<ShareRecord[]>([]);
	let loading = $state(true);
	let error = $state<string | null>(null);

	onMount(() => {
		void load();
	});

	async function load() {
		loading = true;
		error = null;
		try {
			shares = (await listShares()).shares.filter(
				(share) => !isLocalDesktop() || isRemotePath(share.id)
			);
		} catch (err) {
			error = err instanceof Error ? err.message : 'Unable to load share links.';
		} finally {
			loading = false;
		}
	}
</script>

{#if loading}
	<div class="flex justify-center py-8"><Spinner /></div>
{:else if error}
	<div class="flex items-center justify-between gap-3 py-2">
		<p class="m-0 text-[13px] text-danger" role="alert">{error}</p>
		<Button variant="secondary" size="sm" onclick={() => void load()}>Retry</Button>
	</div>
{:else if shares.length === 0}
	<div class="flex min-h-full flex-col items-center justify-center gap-4">
		<svg viewBox="0 0 300 164" aria-hidden="true" class="w-64 max-w-full text-accent">
			<path
				d="M8 139C86 174 128 58 77 82C35 102 95 167 172 94"
				fill="none"
				stroke="currentColor"
				stroke-opacity=".65"
				stroke-width="2"
				stroke-dasharray="5 7"
				stroke-linecap="round"
			/>
			<g class="plane">
				<path fill="#8479dc" d="M148 83L169 132L254 21Z" />
				<path fill="#beb1ff" d="M169 132L174 92L254 21Z" />
				<path fill="#e9dcff" d="M92 64L254 21L148 83Z" />
				<path fill="#b2a1ff" d="M174 92L254 21L220 124Z" />
				<path fill="#fff" opacity=".5" d="M92 64L254 21L105 68Z" />
			</g>
			<path
				fill="#fdc087"
				d="M98 7Q98 22 110 22Q98 22 98 37Q98 22 86 22Q98 22 98 7 M260 93Q260 104 269 104Q260 104 260 115Q260 104 251 104Q260 104 260 93"
			/>
		</svg>
		<p class="text-lg font-medium tracking-tight">No shared links.</p>
	</div>
{:else}
	<h3 class="mb-5 text-xl font-semibold tracking-tight">
		{shares.length} active {shares.length === 1 ? 'link' : 'links'}
	</h3>
	<div class="overflow-hidden rounded-xl bg-surface-primary">
		<ShareLinkList
			{shares}
			showItem
			onrevoked={(share) => (shares = shares.filter((existing) => existing.id !== share.id))}
		/>
	</div>
{/if}

<style>
	@media (prefers-reduced-motion: no-preference) {
		.plane {
			animation: glide 5s ease-in-out infinite;
		}
		@keyframes glide {
			50% {
				transform: translate(6px, -7px);
			}
		}
	}
</style>
