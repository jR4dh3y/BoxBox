<script module lang="ts">
	import type { ServerInfo } from '#lib/api/system.js';

	let cachedServerInfo = $state<ServerInfo | null>(null);
</script>

<script lang="ts">
	/** Settings → About: what BoxBox is, the server's build, and the project, as the desktop shows it. */
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { onMount } from 'svelte';
	import { Bug, Heart, Star } from 'lucide-svelte';
	import { fetchServerInfo } from '#lib/api/system.js';
	import { profileArtStore } from '#lib/settings/profileArt.svelte.js';
	import { versionLabel } from '#lib/settings/versionLabel.js';
	import CoverArt from '../onboarding/CoverArt.svelte';

	const REPOSITORY = 'https://github.com/jR4dh3y/BoxBox';
	const SPONSOR = 'https://github.com/sponsors/jR4dh3y';
	const ISSUES = 'https://github.com/jR4dh3y/BoxBox/issues';

	const linkClass =
		'inline-flex items-center gap-2 rounded-md border px-3 py-2 text-[13px] no-underline transition-colors';

	let serverInfoFailed = $state(false);

	onMount(() => {
		void profileArtStore.load();
		// Asked each time About opens, so an upgraded server is never shown stale.
		void fetchServerInfo()
			.then((info) => {
				cachedServerInfo = info;
				serverInfoFailed = false;
			})
			.catch(() => {
				if (!cachedServerInfo) serverInfoFailed = true;
			});
	});
</script>

<div class="flex min-h-full flex-col items-center gap-5 text-center">
	<div class="relative mb-4 h-28 w-full sm:h-36">
		<div class="size-full overflow-hidden rounded-xl bg-surface-primary">
			{#if profileArtStore.current.kind === 'ready'}
				<CoverArt cover={profileArtStore.current.art.cover} />
			{:else if profileArtStore.current.kind === 'failed'}
				<CoverArt cover={{ kind: 'default' }} />
			{/if}
		</div>
		<img
			src="/logo-boxbox-3d.svg"
			alt=""
			class="absolute -bottom-10 left-1/2 size-24 -translate-x-1/2 drop-shadow-xl"
		/>
	</div>
	<h3 class="text-2xl font-semibold tracking-tight">BoxBox</h3>
	<dl
		class="w-full max-w-[420px] divide-y divide-border-secondary rounded-lg bg-surface-primary text-[13px]"
	>
		{#if accountStore.me?.serverName}<div class="flex justify-between gap-4 px-4 py-2">
				<dt class="text-text-secondary">Server</dt>
				<dd class="truncate">{accountStore.me.serverName}</dd>
			</div>{/if}
		<div class="flex justify-between gap-4 px-4 py-2">
			<dt class="text-text-secondary">Version</dt>
			<dd class="truncate select-text">
				{#if cachedServerInfo}
					{versionLabel(cachedServerInfo.version)}
				{:else if serverInfoFailed}
					Server version unavailable
				{:else}
					<span aria-hidden="true">&nbsp;</span>
				{/if}
			</dd>
		</div>
	</dl>
	<footer class="mt-auto">
		<p class="mb-3 text-xs text-text-secondary">
			Free and open source. A star or a sponsorship keeps it going.
		</p>
		<div class="flex flex-wrap justify-center gap-2">
			<a
				class="{linkClass} border-border-primary text-text-primary hover:bg-surface-elevated"
				href={REPOSITORY}
				target="_blank"
				rel="noopener noreferrer"
			>
				<Star class="fill-amber-300/30 text-amber-300" size={16} />Star on GitHub
			</a>
			<a
				class="{linkClass} border-border-primary text-text-primary hover:bg-surface-elevated"
				href={SPONSOR}
				target="_blank"
				rel="noopener noreferrer"
			>
				<Heart class="fill-pink-400/30 text-pink-400" size={16} />Sponsor
			</a>
			<a
				class="{linkClass} border-border-primary text-text-primary hover:bg-surface-elevated"
				href={ISSUES}
				target="_blank"
				rel="noopener noreferrer"
			>
				<Bug size={16} />Report an issue
			</a>
		</div>
	</footer>
</div>
