<script lang="ts">
	import PaneMessage from './ui/PaneMessage.svelte';
	import ConfirmDialog from '#lib/components/ui/ConfirmDialog.svelte';
	/** Public recipient page for file and folder share links: path bar on top, file list and preview below. */
	import { onDestroy, onMount } from 'svelte';
	import { afterNavigate, beforeNavigate } from '$app/navigation';
	import { page } from '$app/state';
	import {
		Archive,
		ChevronLeft,
		ChevronRight,
		Download,
		FolderOpen,
		FolderUp,
		Trash2,
		Upload
	} from 'lucide-svelte';
	import Button from '#lib/components/ui/Button.svelte';
	import ProgressBar from '#lib/components/ui/ProgressBar.svelte';
	import Spinner from '#lib/components/ui/Spinner.svelte';
	import Notifications from '#lib/components/Notifications.svelte';
	import {
		ApiRequestError,
		getShareInfo,
		hasShareExpiry,
		deleteShareItem,
		listShareItems,
		shareArchiveUrl,
		shareDownloadUrl,
		sharePreviewUrl,
		shareWallpaperUrl,
		type ShareInfoResponse,
		type ShareItem
	} from '#lib/api/index.js';
	import { shareWallpaperStore } from '#lib/stores/shareWallpaper.svelte.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';
	import { getFileIcon, getPreviewType } from '#lib/utils/fileTypes.js';
	import { formatFileSize, formatRelativeTime } from '#lib/utils/format.js';
	import { getShareAccessLabel } from '#lib/utils/shareAccess.js';
	import {
		entriesFromDataTransfer,
		entriesFromFiles,
		foldersFor,
		type UploadEntry
	} from '#lib/utils/uploadEntries.js';
	import { loadPreviewComponent } from '#lib/components/preview/registry.js';
	import { uploadShareEntries, uploadShareFile } from '#lib/share/uploads.js';

	interface SelectedFile {
		/** Path inside the shared folder; undefined for a single-file share. */
		path?: string;
		name: string;
		size: number;
	}

	let {
		initialInfo
	}: {
		initialInfo: (token: string) => Promise<ShareInfoResponse>;
	} = $props();

	const codePreview = loadPreviewComponent('code');
	const token = $derived(page.params.token ?? '');

	let info = $state<ShareInfoResponse | null>(null);
	let loading = $state(true);
	let gone = $state(false);
	let loadError = $state<string | null>(null);
	let folderPath = $state('');
	let folderItems = $state<ShareItem[]>([]);
	let folderLoading = $state(false);
	let folderError = $state<string | null>(null);
	let folderRequestId = 0;
	let shareRequestId = 0;
	let pendingDelete = $state<ShareItem | null>(null);
	let selected = $state<SelectedFile | null>(null);
	let uploadInput: HTMLInputElement;
	let folderUploadInput: HTMLInputElement;
	let uploadingName = $state<string | null>(null);
	let uploadController: AbortController | undefined;
	let uploadProgress = $state(0);
	let isDragOver = $state(false);

	const breadcrumbs = $derived(folderPath ? folderPath.split('/') : []);
	const folderFiles = $derived(folderItems.filter((item) => !item.isDir));
	const selectedIndex = $derived(
		selected ? folderFiles.findIndex((item) => item.path === selected?.path) : -1
	);
	const previewType = $derived(selected ? getPreviewType(selected.name) : 'unsupported');
	const isTextPreview = $derived(previewType === 'code' || previewType === 'text');
	const previewUrl = $derived(selected ? sharePreviewUrl(token, selected.path) : '');
	const linkSummary = $derived.by(() => {
		if (!info) return '';
		const parts = info.isFolder
			? [getShareAccessLabel(info.permissions)]
			: [formatFileSize(info.size), 'View only'];
		if (info.permissions.upload) parts.push(`${formatFileSize(info.maxUploadBytes)} per file`);
		parts.push(
			hasShareExpiry(info.expiresAt)
				? `Expires ${formatRelativeTime(info.expiresAt)}`
				: 'Never expires'
		);
		return parts.join(' · ');
	});

	const panelClass = 'flex min-h-0 flex-col overflow-hidden rounded-xl bg-surface-secondary';
	const crumbClass =
		'min-w-0 shrink cursor-pointer truncate border-none bg-transparent p-0 text-[13px] text-text-secondary hover:text-text-primary';
	const iconButtonClass =
		'flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-md border-none bg-transparent text-text-secondary transition-colors duration-100 hover:bg-surface-elevated hover:text-text-primary disabled:cursor-not-allowed disabled:opacity-50';

	onMount(() => void loadShare(initialInfo));
	afterNavigate(({ from, to, shallow, type }) => {
		if (shallow && type === 'goto') return;
		if (from && from.route.id === to?.route.id && from.params?.token !== to?.params?.token)
			void loadShare();
	});

	beforeNavigate(({ to, shallow, type }) => {
		if (shallow && type === 'goto') return;

		if (to?.params?.token !== token) {
			pendingDelete = null;
			uploadController?.abort();
			uploadController = undefined;
			uploadingName = null;
			folderRequestId += 1;
		}
	});
	onDestroy(() => {
		uploadController?.abort();
		shareRequestId += 1;
		folderRequestId += 1;
		shareWallpaperStore.current = null;
	});

	async function loadShare(readInfo = getShareInfo) {
		const requestId = ++shareRequestId;
		const shareToken = token;
		loading = true;
		gone = false;
		loadError = null;
		info = null;
		selected = null;
		folderRequestId += 1;
		folderPath = '';
		folderItems = [];
		try {
			const shareInfo = await readInfo(shareToken);
			if (requestId !== shareRequestId || shareToken !== token) return;
			info = shareInfo;
			shareWallpaperStore.current = shareInfo.wallpaper
				? {
						url: shareWallpaperUrl(shareToken, shareInfo.wallpaper.version),
						mode: shareInfo.wallpaper.mode,
						frostedGlass: shareInfo.wallpaper.frostedGlass
					}
				: null;
			if (shareInfo.isFolder) {
				await loadFolder('');
			} else {
				selected = { name: shareInfo.fileName, size: shareInfo.size };
			}
		} catch (error) {
			if (requestId !== shareRequestId || shareToken !== token) return;
			if (error instanceof ApiRequestError && error.status === 404) {
				gone = true;
			} else {
				loadError = error instanceof Error ? error.message : 'Unable to load this share.';
			}
		} finally {
			if (requestId === shareRequestId && shareToken === token) loading = false;
		}
	}

	async function loadFolder(path: string) {
		const requestId = ++folderRequestId;
		folderLoading = true;
		folderError = null;
		try {
			const response = await listShareItems(token, path);
			if (requestId !== folderRequestId) return;
			folderPath = response.path;
			folderItems = response.items;
		} catch (error) {
			if (requestId !== folderRequestId) return;
			if (error instanceof ApiRequestError && error.status === 404) {
				gone = true;
			} else {
				folderError = error instanceof Error ? error.message : 'Unable to load this folder.';
			}
		} finally {
			if (requestId === folderRequestId) folderLoading = false;
		}
	}

	function openItem(item: ShareItem) {
		if (item.isDir) {
			selected = null;
			void loadFolder(item.path);
		} else {
			selected = { path: item.path, name: item.name, size: item.size };
		}
	}

	/** Step to the previous (-1) or next (1) file in the current folder. */
	function stepFile(offset: number) {
		const item = folderFiles[selectedIndex + offset];
		if (selectedIndex >= 0 && item) openItem(item);
	}

	function handleKeydown(event: KeyboardEvent) {
		if (pendingDelete) return;
		if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
		const target = event.target;
		if (
			target instanceof Element &&
			target.closest(
				'input, textarea, select, audio, video, [contenteditable="true"], .monaco-editor'
			)
		) {
			return;
		}
		const offset = event.key === 'ArrowLeft' ? -1 : 1;
		if (selectedIndex < 0 || !folderFiles[selectedIndex + offset]) return;
		event.preventDefault();
		stepFile(offset);
	}

	function goToBreadcrumb(index: number) {
		selected = null;
		void loadFolder(index < 0 ? '' : breadcrumbs.slice(0, index + 1).join('/'));
	}

	async function handleDeleteItem(item: ShareItem) {
		pendingDelete = null;
		try {
			await deleteShareItem(token, item.path);
			if (selected?.path === item.path) selected = null;
			await loadFolder(folderPath);
		} catch (error) {
			if (error instanceof ApiRequestError && error.status === 404) {
				gone = true;
				return;
			}
			toastStore.error(error instanceof Error ? error.message : 'Unable to delete this item');
		}
	}

	function handleUploadChange(event: Event) {
		const input = event.currentTarget;
		if (!(input instanceof HTMLInputElement)) return;
		const entries = input.files ? entriesFromFiles(input.files) : [];
		input.value = '';
		void uploadEntries(entries);
	}

	function handleDragOver(event: DragEvent) {
		if (!info?.permissions.upload) return;
		event.preventDefault();
		isDragOver = true;
	}

	function handleDrop(event: DragEvent) {
		isDragOver = false;
		if (!info?.permissions.upload || !event.dataTransfer) return;
		event.preventDefault();
		// Reading a dropped folder is async; upload to where it was dropped.
		const destination = { token, path: folderPath };
		void entriesFromDataTransfer(event.dataTransfer)
			.then((entries) => uploadEntries(entries, destination))
			.catch(() => toastStore.error('Unable to read the dropped items'));
	}

	/** Upload files one by one into the current folder, creating folders first (full access only). */
	async function uploadEntries(entries: UploadEntry[], destination = { token, path: folderPath }) {
		if (
			destination.token !== token ||
			!info?.permissions.upload ||
			uploadingName ||
			entries.length === 0
		)
			return;
		const tooLarge = entries.find(
			({ file }) => info && info.maxUploadBytes > 0 && file.size > info.maxUploadBytes
		);
		if (tooLarge) {
			toastStore.error(`This link allows files up to ${formatFileSize(info.maxUploadBytes)}.`);
			return;
		}
		const folders = foldersFor(entries);
		if (folders.length > 0 && !info.permissions.manage) {
			toastStore.error('This link can only receive files, not folders.');
			return;
		}

		// Claim the busy state before awaiting, so a second pick or drop waits its turn.
		uploadingName = entries[0].relativePath;
		const controller = new AbortController();
		uploadController = controller;
		try {
			await uploadShareEntries({
				...destination,
				entries,
				signal: controller.signal,
				onFile: (name) => (uploadingName = name),
				onProgress: (percent) => (uploadProgress = percent)
			});
		} catch (error) {
			if (controller.signal.aborted) return;
			if (error instanceof ApiRequestError && error.status === 404) {
				gone = true;
			} else {
				toastStore.error(error instanceof Error ? error.message : 'Unable to add these files');
			}
		} finally {
			if (uploadController === controller) {
				uploadController = undefined;
				uploadingName = null;
			}
			if (!controller.signal.aborted && destination.token === token) void loadFolder(folderPath);
		}
	}

	/** Full-access links save edits by replacing the file with the new content. */
	async function saveSelectedFile(content: string) {
		if (!selected?.path) return;
		await uploadShareFile({
			token,
			path: selected.path,
			file: new Blob([content], { type: 'text/plain' })
		});
		void loadFolder(folderPath);
	}
</script>

<svelte:window onkeydown={handleKeydown} />
<svelte:head><title>{info?.fileName ?? 'Shared'} - BoxBox</title></svelte:head>

<input bind:this={uploadInput} type="file" multiple class="hidden" onchange={handleUploadChange} />

<input
	bind:this={folderUploadInput}
	type="file"
	webkitdirectory
	class="hidden"
	onchange={handleUploadChange}
/>

{#if pendingDelete}
	{@const item = pendingDelete}
	<ConfirmDialog
		question={`Delete “${item.name}” from this shared folder?`}
		action="Delete"
		oncancel={() => (pendingDelete = null)}
		onconfirm={() => void handleDeleteItem(item)}
	/>
{/if}

<!-- Without an owner wallpaper the page is plain; with one, it shows between the panels. -->
<div
	class="flex h-dvh flex-col gap-3 p-3 text-text-primary {shareWallpaperStore.current
		? ''
		: 'bg-surface-primary'}"
>
	<header
		class="flex shrink-0 flex-wrap items-center gap-2 rounded-xl bg-surface-secondary px-3 py-2"
	>
		<img src="/logo-boxbox-3d.svg" alt="BoxBox" class="mr-1 h-8 w-auto shrink-0" />
		<nav
			class="flex min-w-0 flex-1 items-center gap-1.5 rounded-md bg-surface-primary px-2 py-1 text-[13px] whitespace-nowrap max-sm:basis-[calc(100%-5rem)]"
			aria-label="Path"
		>
			{#if info}
				{#if info.isFolder}
					{#if breadcrumbs.length || selected}
						<button type="button" class={crumbClass} onclick={() => goToBreadcrumb(-1)}>
							{info.fileName}
						</button>
					{:else}
						<span class="truncate text-text-primary">{info.fileName}</span>
					{/if}
					{#each breadcrumbs as crumb, index (index)}
						<span class="text-xs text-text-muted">/</span>
						{#if index < breadcrumbs.length - 1 || selected}
							<button type="button" class={crumbClass} onclick={() => goToBreadcrumb(index)}>
								{crumb}
							</button>
						{:else}
							<span class="truncate text-text-primary">{crumb}</span>
						{/if}
					{/each}
				{/if}
				{#if selected}
					{#if info.isFolder}<span class="text-xs text-text-muted">/</span>{/if}
					<span class="truncate text-text-primary" title={selected.name}>{selected.name}</span>
				{/if}
			{/if}
		</nav>
		{#if info?.isFolder && selected}
			<button
				type="button"
				class={iconButtonClass}
				title="Previous file"
				aria-label="Previous file"
				disabled={selectedIndex <= 0}
				onclick={() => stepFile(-1)}
			>
				<ChevronLeft size={16} />
			</button>
			<button
				type="button"
				class={iconButtonClass}
				title="Next file"
				aria-label="Next file"
				disabled={selectedIndex < 0 || selectedIndex >= folderFiles.length - 1}
				onclick={() => stepFile(1)}
			>
				<ChevronRight size={16} />
			</button>
		{/if}
		{#if info?.permissions.download && selected}
			<a
				class={iconButtonClass}
				href={shareDownloadUrl(token, selected.path)}
				title="Download {selected.name}"
				aria-label="Download {selected.name}"
			>
				<Download size={16} />
			</a>
		{/if}
		{#if info?.isFolder && info.permissions.download}
			<a
				class={iconButtonClass}
				href={shareArchiveUrl(token, folderPath || undefined)}
				title="Download folder as ZIP"
				aria-label="Download folder as ZIP"
			>
				<Archive size={16} />
			</a>
		{/if}
		{#if info?.permissions.upload}
			<button
				type="button"
				class={iconButtonClass}
				title="Upload files"
				aria-label="Upload files"
				disabled={uploadingName !== null}
				onclick={() => uploadInput?.click()}
			>
				<Upload size={16} />
			</button>
		{/if}
		{#if info?.permissions.manage}
			<button
				type="button"
				class={iconButtonClass}
				title="Upload folder"
				aria-label="Upload folder"
				disabled={uploadingName !== null}
				onclick={() => folderUploadInput?.click()}
			>
				<FolderUp size={16} />
			</button>
		{/if}
	</header>

	{#if loading || gone || loadError}
		<div class="{panelClass} flex-1 items-center justify-center gap-3 px-6 text-center">
			{#if loading}
				<Spinner />
			{:else if gone}
				<p class="m-0 text-sm text-text-primary">This share is no longer available.</p>
			{:else}
				<p class="m-0 text-sm text-text-secondary">{loadError}</p>
				<Button variant="secondary" size="sm" onclick={() => void loadShare()}>Retry</Button>
			{/if}
		</div>
	{:else if info}
		<div class="flex min-h-0 flex-1 flex-col gap-3 md:flex-row">
			{#if info.isFolder}
				<aside
					class="{panelClass} max-h-[45vh] md:max-h-none md:w-80 md:shrink-0 {isDragOver
						? 'outline-2 outline-accent'
						: ''}"
					ondragover={handleDragOver}
					ondragleave={() => (isDragOver = false)}
					ondrop={handleDrop}
				>
					<div class="min-h-0 flex-1 overflow-auto py-1">
						{#if folderError}
							<PaneMessage error message={folderError}>
								<Button variant="secondary" size="sm" onclick={() => void loadFolder(folderPath)}>
									Retry
								</Button>
							</PaneMessage>
						{:else if folderLoading && folderItems.length === 0}
							<div class="flex justify-center py-8"><Spinner /></div>
						{:else if folderItems.length === 0}
							<PaneMessage icon={FolderOpen} message="This folder is empty" />
						{:else}
							{#each folderItems as item (item.path)}
								{@const ItemIcon = getFileIcon(item.name, item.isDir)}
								{@const isSelected = !item.isDir && selected?.path === item.path}
								<div
									class="group flex h-8 items-center text-[13px] {isSelected
										? 'bg-selection text-white'
										: 'hover:bg-surface-tertiary'}"
								>
									<button
										type="button"
										class="flex h-full min-w-0 flex-1 cursor-pointer items-center gap-2 border-none bg-transparent px-3 text-left text-inherit"
										onclick={() => openItem(item)}
									>
										<span
											class="flex w-5 shrink-0 justify-center {item.isDir
												? 'text-folder'
												: isSelected
													? 'text-white'
													: 'text-text-secondary'}"
										>
											<ItemIcon size={16} />
										</span>
										<span class="min-w-0 flex-1 truncate {item.isDir ? 'text-folder' : ''}">
											{item.name}
										</span>
										{#if !item.isDir}
											<span
												class="shrink-0 text-xs tabular-nums {isSelected
													? 'text-white/70'
													: 'text-text-muted'}"
											>
												{formatFileSize(item.size)}
											</span>
										{/if}
									</button>
									{#if info.permissions.delete}
										<button
											type="button"
											class="mr-1 flex size-8 shrink-0 cursor-pointer items-center justify-center rounded border-none bg-transparent text-text-secondary opacity-0 group-hover:opacity-100 hover:bg-danger/15 hover:text-danger focus-visible:opacity-100 pointer-coarse:opacity-100"
											title="Delete {item.name}"
											aria-label="Delete {item.name}"
											onclick={() => (pendingDelete = item)}
										>
											<Trash2 size={15} />
										</button>
									{/if}
								</div>
							{/each}
						{/if}
					</div>

					<div
						class="shrink-0 border-t border-border-secondary px-3 py-1.5 text-xs text-text-secondary"
					>
						{#if uploadingName}
							<div class="flex items-center gap-2">
								<span class="min-w-0 flex-1 truncate">Uploading {uploadingName}</span>
								<span class="tabular-nums">{uploadProgress}%</span>
							</div>
							<div class="mt-1"><ProgressBar value={uploadProgress} size="sm" /></div>
						{:else}
							{linkSummary}
						{/if}
					</div>
				</aside>
			{/if}

			<main class="{panelClass} flex-1">
				{#if selected}
					<div class="flex min-h-0 flex-1 items-center justify-center overflow-auto">
						{#if !info.permissions.view}
							<p class="m-0 text-[13px] text-text-muted">Preview is turned off for this link.</p>
						{:else if previewType === 'image'}
							<img
								src={previewUrl}
								alt={selected.name}
								class="max-h-full max-w-full object-contain"
							/>
						{:else if previewType === 'video'}
							<!-- svelte-ignore a11y_media_has_caption -->
							<video
								src={previewUrl}
								controls
								preload="metadata"
								playsinline
								class="max-h-full max-w-full"
							></video>
						{:else if previewType === 'audio'}
							<audio src={previewUrl} controls preload="metadata" class="w-full max-w-md"></audio>
						{:else if previewType === 'pdf'}
							<iframe
								sandbox=""
								src={previewUrl}
								title={selected.name}
								class="h-full w-full border-0"
							></iframe>
						{:else if isTextPreview}
							{#await codePreview}
								<Spinner />
							{:then CodePreview}
								{#if CodePreview}
									{#key previewUrl}
										<CodePreview
											url={previewUrl}
											filename={selected.name}
											onSave={info.permissions.manage ? saveSelectedFile : undefined}
										/>
									{/key}
								{/if}
							{/await}
						{:else}
							<p class="m-0 text-[13px] text-text-muted">No preview for this file type.</p>
						{/if}
					</div>

					{#if !info.isFolder}
						<div
							class="shrink-0 border-t border-border-secondary px-3 py-1.5 text-xs text-text-secondary"
						>
							{linkSummary}
						</div>
					{/if}
				{:else}
					<div class="flex flex-1 items-center justify-center">
						<p class="m-0 text-[13px] text-text-muted">Select a file to preview</p>
					</div>
				{/if}
			</main>
		</div>
	{/if}
</div>

<Notifications />
