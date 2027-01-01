<script module lang="ts">
	let cachedVersion = $state<string | null>(null);
</script>

<script lang="ts">
	import { onMount } from 'svelte';
	import WindowPreview from '../WindowPreview.svelte';
	import { ArrowUpRight, Download, Package } from 'lucide-svelte';
	import { fetchServerInfo } from '#lib/api/system.js';
	import { desktopDownloads } from '#lib/onboarding/desktopDownloads.js';

	onMount(() => {
		void fetchServerInfo().then(
			(info) => (cachedVersion = info.version),
			() => undefined
		);
	});
	const downloads = $derived(desktopDownloads(cachedVersion));
</script>

<div class="flex min-h-full flex-col">
	<div class="my-auto">
		<div class="flex flex-col items-center text-center">
			<div
				class="laptop relative mb-5 flex h-[104px] w-48 items-end justify-center rounded-xl border-[5px] border-[#32323b] bg-surface-primary shadow-lg max-[360px]:mb-4 max-[360px]:h-[92px]"
				aria-hidden="true"
			>
				<WindowPreview compact view="grid" />
			</div>
			<h1 tabindex="-1" class="mb-1!">Download BoxBox</h1>
			<p class="mb-4 text-[13px] text-text-muted">Optional desktop app</p>
		</div>
		<div class="flex flex-col divide-y divide-border-secondary rounded-2xl bg-surface-primary">
			{#each ['Windows', 'Linux'] as os (os)}
				<a
					href={os === 'Windows' ? downloads.windows : downloads.linux}
					target="_blank"
					rel="noopener noreferrer"
					class="download-option group flex h-[50px] items-center gap-3 px-4 text-sm font-medium text-text-primary transition-colors first:rounded-t-2xl hover:bg-surface-tertiary"
				>
					{#if os === 'Windows'}
						<svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true" fill="#439cff">
							<path d="M1 2H11V12H1ZM13 2H23V12H13ZM1 14H11V24H1ZM13 14H23V24H13Z" />
						</svg>
					{:else}
						<svg width="22" height="24" viewBox="0 0 24 26" aria-hidden="true">
							<path
								fill="#292d39"
								stroke="#9296a0"
								d="M12 1C6 1 7 6 6 10S0 17 2 21Q12 27 22 21C24 17 19 14 18 10S18 1 12 1Z"
							/><g fill="#fff">
								<ellipse cx="12" cy="16" rx="6.8" ry="7.5" /><ellipse
									cx="10"
									cy="7"
									rx="1.6"
									ry="2.4"
								/><ellipse cx="14" cy="7" rx="1.6" ry="2.4" />
							</g><path
								fill="#ffb53a"
								d="M8 9Q12 5 16 9L12 12ZM1 23Q3 16 9 22L10 25ZM23 23Q21 16 15 22L14 25Z"
							/>
						</svg>
					{/if}
					Download for {os}
					<Download size={17} class="ml-auto text-text-muted group-hover:text-text-primary" />
				</a>
			{/each}

			<a
				class="download-option flex h-[46px] items-center gap-3 rounded-b-2xl px-4 text-sm font-medium text-text-secondary transition-colors hover:bg-surface-tertiary hover:text-text-primary"
				href={downloads.release}
				target="_blank"
				rel="noopener noreferrer"
			>
				<Package size={20} class="mx-px" /> All downloads <ArrowUpRight size={17} class="ml-auto" />
			</a>
		</div>
	</div>
</div>

<style>
	.laptop {
		--color-surface-primary: #101113;
		--color-surface-secondary: #1c1d20;
		background-image: radial-gradient(
			ellipse at 50% 110%,
			var(--color-accent-muted),
			transparent 90%
		);
	}
	.laptop::after {
		content: '';
		position: absolute;
		inset: auto -22px -11px;
		height: 8px;
		border-radius: 2px 2px 8px 8px;
		background: linear-gradient(
			90deg,
			#8a8c99,
			#e5e7f0 5%,
			#bbbcc7 42%,
			#878996 43% 57%,
			#bcbeca 58%,
			#e8ebf2 95%,
			#81838c
		);
		box-shadow:
			inset 0 -3px #25273355,
			0 4px 4px #0002;
	}
</style>
