<script lang="ts">
	import { Download } from 'lucide-svelte';
	import { fetchServerInfo } from '#lib/api/system.js';
	import { desktopDownloads } from '#lib/onboarding/desktopDownloads.js';

	let serverVersion = $state<string | null>(null);
	void fetchServerInfo().then(
		(info) => (serverVersion = info.version),
		() => undefined
	);
	const downloads = $derived(desktopDownloads(serverVersion));

	const downloadClass =
		'inline-flex min-h-10 sm:flex-1 items-center justify-center gap-2 rounded-md border border-border-primary bg-surface-primary px-3 text-[13px] font-medium text-text-primary transition hover:border-accent hover:bg-surface-tertiary motion-safe:active:scale-[.98]';
</script>

<h1 tabindex="-1">Download BoxBox</h1>
<div class="flex flex-col gap-4">
	<div class="flex flex-col gap-2.5 sm:flex-row">
		<a class={downloadClass} href={downloads.windows} target="_blank" rel="noopener noreferrer">
			<Download size={16} />
			Download for Windows
		</a>
		<a class={downloadClass} href={downloads.linux} target="_blank" rel="noopener noreferrer">
			<Download size={16} />
			Download for Linux
		</a>
	</div>

	<p class="m-0 text-xs text-text-muted">
		<a
			class="text-text-muted hover:text-text-primary hover:underline"
			href={downloads.release}
			target="_blank"
			rel="noopener noreferrer"
		>
			All downloads
		</a>
	</p>
</div>
