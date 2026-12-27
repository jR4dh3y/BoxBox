<script lang="ts">
	import { ArrowUpRight, Download } from 'lucide-svelte';
	import { fetchServerInfo } from '#lib/api/system.js';
	import { desktopDownloads } from '#lib/onboarding/desktopDownloads.js';

	let serverVersion = $state<string | null>(null);
	void fetchServerInfo().then(
		(info) => (serverVersion = info.version),
		() => undefined
	);
	const downloads = $derived(desktopDownloads(serverVersion));
</script>

<div class="group flex flex-col items-center">
	<div
		class="laptop relative mb-5 flex h-[116px] w-48 items-center justify-center rounded-xl border-[5px] border-[#32323b] bg-[url('/alpine.svg')] bg-cover bg-[65%] shadow-xl"
		aria-hidden="true"
	>
		<div
			class="flex h-[72px] w-32 overflow-hidden rounded-md border border-white/60 bg-[#f4f3fd] shadow-lg motion-safe:transition-transform motion-safe:group-hover:-translate-y-1"
		>
			<div class="flex w-8 flex-col gap-1 bg-[#dfddec] px-1 py-2">
				<span class="mb-1 h-1 w-4 rounded bg-[#b2afc1]"></span>
				{#each [0, 1, 2, 3] as item (item)}<span
						class="h-1 rounded {item === 1 ? 'bg-[#74aaff]' : 'bg-[#c6c3d6]'}"
					></span>{/each}
			</div>
			<div class="flex-1">
				<div class="flex h-3 items-center justify-end gap-0.5 border-b border-black/10 px-1">
					{#each [0, 1, 2] as dot (dot)}<span class="size-[3px] rounded-full bg-black/25"
						></span>{/each}
				</div>
				<div class="grid grid-cols-3 place-items-center gap-y-2 p-2">
					{#each ['#5ba3ff', '#ffac54', '#8287fa', '#69ceab', '#5ba3ff', '#ec82a6'] as color, index (index)}
						<span class="folder" style:background-color={color}></span>
					{/each}
				</div>
			</div>
		</div>
	</div>
	<h1 tabindex="-1">Download BoxBox</h1>
</div>
<div class="grid gap-2">
	{#each ['Windows', 'Linux'] as os (os)}
		<a
			href={os === 'Windows' ? downloads.windows : downloads.linux}
			target="_blank"
			rel="noopener noreferrer"
			class="group flex h-[52px] items-center gap-3 rounded-xl border border-border-primary px-4 text-sm font-medium text-text-primary transition-colors hover:bg-surface-tertiary"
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
</div>
<div class="mt-4 flex justify-center">
	<a
		class="inline-flex items-center gap-1 text-[13px] text-text-secondary hover:text-text-primary"
		href={downloads.release}
		target="_blank"
		rel="noopener noreferrer"
	>
		All downloads <ArrowUpRight size={14} />
	</a>
</div>

<style>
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
	.folder {
		position: relative;
		width: 18px;
		height: 13px;
		border-radius: 2px;
		box-shadow: inset 0 -4px 6px #0001;
	}
	.folder::before {
		content: '';
		position: absolute;
		inset: -2px 50% 80% 0;
		border-radius: 2px 2px 0 0;
		background: inherit;
	}
</style>
