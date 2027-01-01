<script lang="ts">
	/**
	 * UploadPanel - Google Drive style upload panel at the bottom of the notification column
	 * Minimizable, manually closed
	 */
	import { createUploadAnnouncements } from '#lib/browse/uploadAnnouncements.svelte.js';
	import { uploadStore } from '#lib/stores/upload.svelte.js';
	import { uploadHeader } from '#lib/utils/uploadStatus.js';
	import UploadProgress from '#lib/components/UploadProgress.svelte';
	import { ChevronDown, ChevronUp, X } from 'lucide-svelte';
	import { slide } from 'svelte/transition';

	const announcement = createUploadAnnouncements(() => uploadStore.uploads);

	/** Whether the panel is minimized */
	let isMinimized = $state(false);

	/** Whether the panel is visible (user can close it) */
	let isVisible = $state(true);

	/** Track if we should auto-show on new uploads */
	let lastUploadCount = $state(0);

	// Auto-show panel when new uploads are added
	$effect(() => {
		const currentCount = uploadStore.uploads.length;
		if (currentCount > lastUploadCount && !isVisible) {
			isVisible = true;
			isMinimized = false;
		}
		lastUploadCount = currentCount;
	});

	function handleToggleMinimize() {
		isMinimized = !isMinimized;
	}

	function handleClose() {
		isVisible = false;
	}

	function handleCancel(uploadId: string) {
		uploadStore.cancel(uploadId);
	}

	function handleRemove(uploadId: string) {
		uploadStore.remove(uploadId);
	}

	function handleClearCompleted() {
		uploadStore.clearFinished();
	}

	// Header text shows upload status
	const headerText = $derived(uploadHeader(uploadStore.uploads));

	// Only show if visible AND has uploads
	const shouldShow = $derived(isVisible && uploadStore.hasUploads);
</script>

<span class="sr-only" role="status" aria-live="polite">{announcement.message}</span>

{#if shouldShow}
	<div
		class="pointer-events-auto overflow-hidden rounded-xl border border-border-primary bg-surface-secondary shadow-2xl"
		role="region"
		aria-label="Upload progress"
	>
		<!-- Header -->
		<div class="flex h-11 cursor-pointer items-center justify-between pr-2 pl-4 select-none">
			<button
				type="button"
				class="flex h-full flex-1 cursor-pointer items-center text-left text-[13px] font-medium text-text-primary"
				onclick={handleToggleMinimize}
				aria-expanded={!isMinimized}
			>
				{headerText}
			</button>

			<div class="flex items-center gap-1">
				{#if uploadStore.uploads.some((upload) => upload.status === 'complete' || upload.status === 'error' || upload.status === 'cancelled')}
					<button
						type="button"
						class="rounded px-2 py-1 text-xs text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
						onclick={handleClearCompleted}
					>
						Clear finished
					</button>
				{/if}
				<!-- Minimize/Expand button -->
				<button
					type="button"
					class="rounded p-1 text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
					onclick={handleToggleMinimize}
					aria-label={isMinimized ? 'Expand' : 'Minimize'}
				>
					{#if isMinimized}
						<ChevronUp size={16} />
					{:else}
						<ChevronDown size={16} />
					{/if}
				</button>

				<!-- Close button -->
				<button
					type="button"
					class="rounded p-1 text-text-secondary transition-colors hover:bg-surface-elevated hover:text-text-primary"
					onclick={handleClose}
					aria-label="Close upload panel"
				>
					<X size={16} />
				</button>
			</div>
		</div>

		<!-- Content (collapsible) -->
		{#if !isMinimized}
			<div
				class="mx-2 mb-2 overflow-hidden rounded-lg bg-surface-primary"
				transition:slide={{ duration: 200 }}
			>
				<UploadProgress
					uploads={uploadStore.uploads}
					onCancel={handleCancel}
					onRemove={handleRemove}
				/>
			</div>
		{/if}
	</div>
{/if}
