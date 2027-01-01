<script lang="ts">
	import type { FileInfo } from '#lib/api/index.js';
	import { Copy, File as FileIcon, Folder, FolderInput, Share2, X } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { shelfStore } from '#lib/stores/shelf.svelte.js';
	import { executeShelfTransfer } from '#lib/browse/shelfTransfer.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';

	let {
		currentFolder,
		currentReadOnly,
		onShareItem
	}: {
		currentFolder: string;
		currentReadOnly: boolean;
		onShareItem?: (item: FileInfo) => void;
	} = $props();

	async function runTransfer(mode: 'copy' | 'move') {
		const res = await executeShelfTransfer(mode, currentFolder, currentReadOnly);
		if (res.succeeded > 0 && res.failed === 0) {
			toastStore.success(
				`Started ${mode} for ${res.succeeded} shelved item${res.succeeded === 1 ? '' : 's'}.`
			);
		} else if (res.succeeded > 0 && res.failed > 0) {
			toastStore.info(
				`Started ${mode} for ${res.succeeded} item${res.succeeded === 1 ? '' : 's'}; ${res.failed} kept in shelf to retry.`
			);
		} else if (res.errors.length > 0) {
			toastStore.error(res.errors[0]);
		}
	}
</script>

{#if shelfStore.open && shelfStore.count > 0}
	<div
		class="pointer-events-auto flex max-h-[60dvh] w-full flex-col rounded-xl border border-border-primary bg-surface-secondary shadow-lg"
		role="dialog"
		aria-label="File shelf"
	>
		<div class="flex items-center justify-between gap-2 px-3 py-2">
			<div class="text-[13px] font-medium text-text-primary">Shelf ({shelfStore.count})</div>
			<div class="flex items-center gap-1">
				<button
					type="button"
					class="cursor-pointer rounded px-2 py-1 text-xs text-text-secondary hover:bg-surface-elevated hover:text-text-primary"
					disabled={shelfStore.busy}
					onclick={() => shelfStore.clear()}
				>
					Clear
				</button>
				<button
					type="button"
					class="flex h-6 w-6 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary"
					aria-label="Close shelf"
					onclick={() => (shelfStore.open = false)}
				>
					<X size={14} />
				</button>
			</div>
		</div>

		<ul
			class="mx-2 min-h-0 list-none divide-y divide-border-secondary overflow-y-auto rounded-lg bg-surface-primary p-0"
		>
			{#each shelfStore.items as item (item.key)}
				<li class="flex items-start justify-between gap-2 px-3 py-2">
					<div class="flex min-w-0 flex-1 items-start gap-2">
						{#if item.isDir}
							<Folder size={15} class="mt-0.5 shrink-0 text-text-secondary" />
						{:else}
							<FileIcon size={15} class="mt-0.5 shrink-0 text-text-secondary" />
						{/if}
						<div class="min-w-0">
							<div class="truncate text-xs font-medium text-text-primary">{item.name}</div>
							<div class="truncate text-[11px] text-text-muted">{item.sourceFolder}</div>
							{#if item.error}
								<div class="mt-0.5 text-[11px] text-danger" role="alert">{item.error}</div>
							{/if}
						</div>
					</div>
					<div class="flex shrink-0 items-center gap-1">
						{#if onShareItem}
							<button
								type="button"
								class="flex h-6 w-6 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-text-primary"
								aria-label={`Share ${item.name}`}
								title="Share"
								onclick={() =>
									onShareItem({
										name: item.name,
										path: item.path,
										size: item.size,
										isDir: item.isDir,
										modTime: '',
										permissions: ''
									})}
							>
								<Share2 size={13} />
							</button>
						{/if}
						<button
							type="button"
							class="flex h-6 w-6 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-danger"
							aria-label={`Remove ${item.name} from shelf`}
							title="Remove"
							onclick={() => shelfStore.remove(item.key)}
						>
							<X size={13} />
						</button>
					</div>
				</li>
			{/each}
		</ul>

		<div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
			<span class="min-w-0 truncate text-[11px] text-text-secondary">
				{#if currentFolder}
					Target: {currentFolder}
				{:else}
					Open a folder to copy or move
				{/if}
			</span>
			<div class="flex shrink-0 items-center gap-1.5">
				<Button
					variant="secondary"
					size="sm"
					disabled={shelfStore.busy || !currentFolder || currentReadOnly}
					onclick={() => void runTransfer('copy')}
				>
					{#if shelfStore.busy}<Spinner size="sm" />{:else}<Copy size={12} />{/if}
					Copy to
				</Button>
				<Button
					variant="primary"
					size="sm"
					disabled={shelfStore.busy || !currentFolder || currentReadOnly}
					onclick={() => void runTransfer('move')}
				>
					<FolderInput size={12} />
					Move to
				</Button>
			</div>
		</div>
	</div>
{/if}
