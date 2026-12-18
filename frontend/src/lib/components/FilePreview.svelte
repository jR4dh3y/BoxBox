<script lang="ts">
	/**
	 * FilePreview - Modal component for previewing files
	 */
	import {
		X,
		Download,
		ExternalLink,
		Maximize2,
		Minimize2,
		ChevronLeft,
		ChevronRight
	} from 'lucide-svelte';
	import { isNativePath, openDesktopFile } from '#lib/api/desktop.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import type { FileInfo } from '#lib/api/files.js';
	import { getPreviewUrl, getDownloadUrl, saveFileContent } from '#lib/api/files.js';
	import { getPreviewType, type PreviewType } from '#lib/utils/fileTypes.js';
	import { formatFileSize } from '#lib/utils/format.js';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { loadPreviewComponent } from './preview/registry';

	interface Props {
		file: FileInfo | null;
		allFiles?: FileInfo[];
		onNavigate?: (file: FileInfo) => void;
		onFileSaved?: (file: FileInfo) => void;
		onClose: () => void;
	}

	let { file, allFiles = [], onNavigate, onFileSaved, onClose }: Props = $props();

	let isFullscreen = $state(false);
	const isOpen = $derived(file !== null);

	// Closing returns the keyboard to where it was, so shortcuts keep working on the list.
	$effect(() => {
		if (!isOpen) return;
		const opener = document.activeElement;
		return () => {
			if (opener instanceof HTMLElement && opener.isConnected)
				opener.focus({ preventScroll: true });
		};
	});

	const previewType = $derived<PreviewType>(file ? getPreviewType(file.name) : 'unsupported');
	const previewComponent = $derived(loadPreviewComponent(previewType));
	const previewUrl = $derived(file ? getPreviewUrl(file.path) : '');
	// A file on this computer opens in its native app; a browser download would only copy it.
	const native = $derived(file ? isNativePath(file.path) : false);
	const downloadUrl = $derived(file && !native ? getDownloadUrl(file.path) : '');
	const currentIndex = $derived(file ? allFiles.findIndex((item) => item.path === file.path) : -1);
	const hasPrevious = $derived(currentIndex > 0);
	const hasNext = $derived(currentIndex >= 0 && currentIndex < allFiles.length - 1);

	function isInteractiveTarget(target: EventTarget | null): boolean {
		const element = target instanceof HTMLElement ? target : null;
		if (!element) return false;
		return !!element.closest(
			'input, textarea, select, button, [contenteditable="true"], audio, video'
		);
	}

	function navigatePrevious() {
		if (!hasPrevious) return;
		onNavigate?.(allFiles[currentIndex - 1]);
	}

	function navigateNext() {
		if (!hasNext) return;
		onNavigate?.(allFiles[currentIndex + 1]);
	}

	function handleKeydown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			if (isFullscreen) {
				isFullscreen = false;
			} else {
				onClose();
			}
			return;
		}

		if (isInteractiveTarget(event.target)) {
			return;
		}

		if (event.key === 'ArrowLeft') {
			event.preventDefault();
			navigatePrevious();
			return;
		}

		if (event.key === 'ArrowRight') {
			event.preventDefault();
			navigateNext();
		}
	}

	function handleBackdropClick(event: MouseEvent) {
		if (event.target === event.currentTarget) {
			onClose();
		}
	}

	async function saveContent(content: string) {
		if (!file) return;
		onFileSaved?.(await saveFileContent(file.path, content));
	}

	function toggleFullscreen() {
		isFullscreen = !isFullscreen;
	}

	function handleDownload() {
		if (downloadUrl) {
			window.open(downloadUrl, '_blank');
		}
	}

	function openNatively() {
		if (!file) return;
		void openDesktopFile(file.path).catch((error: unknown) =>
			toastStore.error(error instanceof Error ? error.message : 'Open failed')
		);
	}

	const headerBtnClass =
		'w-7 h-7 pointer-coarse:w-9 pointer-coarse:h-9 flex items-center justify-center bg-transparent border-none rounded text-text-secondary cursor-pointer transition-all duration-100 hover:bg-surface-elevated hover:text-text-primary disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-text-secondary';
</script>

<svelte:window onkeydown={handleKeydown} />

{#if file}
	<div
		class="fixed inset-0 z-[1000] flex items-center justify-center bg-black/85 {isFullscreen
			? 'p-0'
			: 'p-0 sm:p-10'}"
		onclick={handleBackdropClick}
		onkeydown={handleKeydown}
		role="dialog"
		aria-modal="true"
		aria-label="File preview"
		tabindex="-1"
	>
		<div
			class="flex h-full w-full flex-col overflow-hidden rounded-lg bg-surface-primary shadow-2xl {isFullscreen
				? 'max-h-none max-w-none rounded-none'
				: 'max-w-[1200px] max-sm:rounded-none sm:max-h-[90vh]'}"
		>
			<!-- Header -->
			<header
				class="flex h-11 shrink-0 items-center justify-between border-b border-border-primary bg-surface-secondary pr-2 pl-4"
			>
				<div class="flex min-w-0 items-center gap-3">
					<span
						class="overflow-hidden text-[13px] font-medium text-ellipsis whitespace-nowrap text-text-primary"
						title={file.name}
					>
						{file.name}
					</span>
					<span class="shrink-0 text-xs text-text-secondary">{formatFileSize(file.size)}</span>
				</div>
				<div class="flex items-center gap-1">
					<button
						type="button"
						class={headerBtnClass}
						onclick={navigatePrevious}
						disabled={!hasPrevious}
						title="Previous file"
					>
						<ChevronLeft size={16} />
					</button>
					<button
						type="button"
						class={headerBtnClass}
						onclick={navigateNext}
						disabled={!hasNext}
						title="Next file"
					>
						<ChevronRight size={16} />
					</button>
					{#if native}
						<button
							type="button"
							class={headerBtnClass}
							onclick={openNatively}
							title="Open in default application"
						>
							<ExternalLink size={16} />
						</button>
					{:else}
						<button type="button" class={headerBtnClass} onclick={handleDownload} title="Download">
							<Download size={16} />
						</button>
					{/if}
					<!-- A phone's preview already fills the screen. -->
					<button
						type="button"
						class="{headerBtnClass} max-sm:hidden"
						onclick={toggleFullscreen}
						title={isFullscreen ? 'Exit fullscreen' : 'Fullscreen'}
					>
						{#if isFullscreen}
							<Minimize2 size={16} />
						{:else}
							<Maximize2 size={16} />
						{/if}
					</button>
					<button type="button" class={headerBtnClass} onclick={onClose} title="Close">
						<X size={16} />
					</button>
				</div>
			</header>

			<!-- Content -->
			<main class="flex flex-1 items-center justify-center overflow-auto">
				{#await previewComponent}
					<Spinner />
				{:then PreviewComponent}
					{#if PreviewComponent && previewType === 'video'}
						<PreviewComponent
							url={previewUrl}
							filename={file.name}
							{downloadUrl}
							sizeBytes={file.size}
						/>
					{:else if PreviewComponent && previewType === 'audio'}
						<PreviewComponent url={previewUrl} filename={file.name} />
					{:else if PreviewComponent && previewType === 'image'}
						<PreviewComponent url={previewUrl} filename={file.name} />
					{:else if PreviewComponent && previewType === 'pdf'}
						<PreviewComponent url={previewUrl} filename={file.name} />
					{:else if PreviewComponent && previewType === 'office'}
						<PreviewComponent url={previewUrl} filename={file.name} {downloadUrl} />
					{:else if PreviewComponent && previewType === 'notebook'}
						<PreviewComponent url={previewUrl} filename={file.name} />
					{:else if PreviewComponent && (previewType === 'code' || previewType === 'text')}
						<PreviewComponent url={previewUrl} filename={file.name} onSave={saveContent} />
					{:else}
						<div class="flex flex-col items-center gap-4 text-sm text-text-secondary">
							<p>Preview not available for this file type</p>
							{#if native}
								<Button variant="primary" onclick={openNatively}>
									<ExternalLink size={16} />
									Open in default application
								</Button>
							{:else}
								<Button variant="primary" onclick={handleDownload}>
									<Download size={16} />
									Download File
								</Button>
							{/if}
						</div>
					{/if}
				{/await}
			</main>
		</div>
	</div>
{/if}
