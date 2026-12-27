<script lang="ts">
	/** Settings → About: what BoxBox is, the server's build, and the project, as the desktop shows it. */
	import { Bug, Heart, Star } from 'lucide-svelte';
	import { fetchServerInfo } from '#lib/api/system.js';
	import { versionLabel } from '#lib/settings/versionLabel.js';

	const REPOSITORY = 'https://github.com/jR4dh3y/BoxBox';
	const SPONSOR = 'https://github.com/sponsors/jR4dh3y';
	const ISSUES = 'https://github.com/jR4dh3y/BoxBox/issues';

	const linkClass =
		'inline-flex items-center gap-2 rounded-xl border px-3 py-2.5 text-[13px] no-underline transition-colors';

	// Asked each time About opens, so an upgraded server is never shown stale.
	const serverInfo = fetchServerInfo();
</script>

<div class="flex min-h-full flex-col items-center justify-center gap-7 text-center">
	<div
		class="relative mb-6 h-36 w-full rounded-2xl bg-[url('/alpine.svg')] bg-cover bg-center sm:h-48"
	>
		<img
			src="/logo-boxbox-3d.svg"
			alt=""
			class="absolute -bottom-12 left-1/2 size-32 -translate-x-1/2 drop-shadow-xl motion-safe:transition-transform motion-safe:hover:-rotate-6"
		/>
	</div>
	<div>
		<h3 class="text-3xl font-semibold tracking-tight">BoxBox</h3>
		<p class="mt-1 text-sm text-text-secondary">
			{#await serverInfo}<span aria-hidden="true">&nbsp;</span>{:then info}
				Server {versionLabel(info.version)}
			{:catch}Server version unavailable{/await}
		</p>
	</div>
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
</div>
