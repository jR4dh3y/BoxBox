<script lang="ts">
	/** Step: clean desktop app downloads without tutorial prose. */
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
		'inline-flex h-10 flex-1 items-center justify-center gap-2 rounded-md bg-accent-solid px-4 text-[13px] font-medium text-white transition-colors hover:bg-accent-solid-hover';
</script>

<div class="flex flex-col gap-4">
	<div>
		<h2 class="m-0 text-lg font-semibold text-text-primary">Download BoxBox</h2>
		<p class="mt-1 mb-0 text-[13px] text-text-secondary">
			Use the desktop app for local files, Google Drive, S3 storage, and this server.
		</p>
	</div>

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
			class="text-text-secondary underline hover:text-text-primary"
			href={downloads.release}
			target="_blank"
			rel="noopener noreferrer"
		>
			All downloads
		</a>
	</p>
</div>
