<script lang="ts">
	import { uploadQueue } from '#lib/stores/uploadQueue.svelte.js';
	import { jobsStore } from '#lib/stores/jobs.svelte.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import LoadError from './LoadError.svelte';
	let { data }: { data: BrowseData } = $props();
	// Uploads keep running without their panel, so closing the error only hides the message.
	let uploadErrorDismissed = $state(false);
</script>

{#if jobsStore.jobs.size}{#await import('./desktop/TransferJobs.svelte') then { default: TransferJobs }}<TransferJobs
		/>{/await}{/if}
{#if data.fileListError && data.displayItems.length > 0}
	<!-- The stale list stays visible, so the failure is a notice instead of a page error. -->
	<div
		role="alert"
		class="pointer-events-auto flex items-center gap-3 rounded-lg border border-border-primary bg-surface-secondary py-2 pr-2 pl-4 text-[13px] shadow-lg"
	>
		<span class="min-w-0 flex-1 text-text-primary">{data.fileListError}</span>
		<button
			type="button"
			class="app-button"
			data-variant="secondary"
			data-size="sm"
			onclick={data.reload}
		>
			Retry
		</button>
	</div>
{/if}
{#if uploadQueue.store?.hasUploads}
	{#await import('#lib/components/UploadPanel.svelte') then { default: UploadPanel }}
		<UploadPanel />
	{:catch}
		{#if !uploadErrorDismissed}
			<LoadError label="upload panel" onClose={() => (uploadErrorDismissed = true)} />
		{/if}
	{/await}
{/if}
{#if jobsStore.waiting.length}
	{#await import('./desktop/TransferQuestions.svelte') then { default: TransferQuestions }}
		<TransferQuestions />
	{/await}
{/if}
