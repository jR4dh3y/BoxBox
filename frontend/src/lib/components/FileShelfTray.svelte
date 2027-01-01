<script lang="ts">
	import type { FileInfo } from '#lib/api/index.js';
	import { Copy, File as FileIcon, Folder, FolderInput, Share2, X } from 'lucide-svelte';
	import { Button, Spinner } from '#lib/components/ui/index.js';
	import { shelfStore } from '#lib/stores/shelf.svelte.js';
	import { isTextEntryTarget } from '#lib/browse/fileShortcuts.js';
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

<svelte:window
	onkeydown={(event) => {
		if (
			event.key === 'Escape' &&
			!event.defaultPrevented &&
			!isTextEntryTarget(event.target) &&
			!document.querySelector('[role="menu"],dialog[open]')
		) {
			event.preventDefault();
			shelfStore.open = false;
		}
	}}
/>

{#if shelfStore.open && shelfStore.count > 0}
	<div
		class="pointer-events-auto flex max-h-[60dvh] w-full flex-col rounded-xl border border-border-primary bg-surface-secondary shadow-lg"
		role="dialog"
		aria-label="File shelf"
	>
		<div class="flex items-center justify-between gap-2 px-3 py-1">
			<div class="text-[13px] font-medium text-text-primary">Shelf ({shelfStore.count})</div>
			<Button
				variant="ghost"
				size="sm"
				disabled={shelfStore.busy}
				onclick={() => shelfStore.clear()}
			>
				{shelfStore.count > 1 ? 'Clear all' : 'Clear'}
			</Button>
		</div>

		<ul
			class="mx-2 min-h-0 list-none divide-y divide-border-secondary overflow-y-auto rounded-lg bg-surface-primary p-0"
		>
			{#each shelfStore.items as item (item.key)}
				{@const Glyph = item.isDir ? Folder : FileIcon}
				<li class="flex items-center gap-2 px-3 py-1.5">
					<Glyph size={15} class="shrink-0 text-text-secondary" />
					<div class="min-w-0 flex-1">
						<div class="flex items-center gap-1.5 text-xs text-text-muted" title={item.path}>
							{#if item.sourceFolder && item.sourceFolder !== item.path}
								<span class="max-w-[40%] shrink-0 truncate">{item.sourceFolder}</span>
								<span>/</span>
							{/if}
							<span class="truncate font-medium text-text-primary">{item.name}</span>
						</div>
						{#if item.error}
							<div class="mt-0.5 text-[11px] wrap-anywhere text-danger" role="alert">
								{item.error}
							</div>
						{/if}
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
						{#if shelfStore.count > 1}
							<button
								type="button"
								class="flex h-6 w-6 cursor-pointer items-center justify-center rounded text-text-secondary hover:bg-surface-elevated hover:text-danger"
								aria-label={`Remove ${item.name} from shelf`}
								title="Remove"
								onclick={() => shelfStore.remove(item.key)}
							>
								<X size={13} />
							</button>
						{/if}
					</div>
				</li>
			{/each}
		</ul>

		<div class="flex items-center gap-2 px-3 py-2">
			<span
				class="min-w-0 flex-1 truncate text-xs text-text-secondary"
				title={currentFolder || 'Open a folder'}
			>
				{#if currentFolder}
					To {currentFolder.split('/').at(-1)}
				{:else}
					Open a folder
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
					Copy
				</Button>
				<Button
					variant="primary"
					size="sm"
					disabled={shelfStore.busy || !currentFolder || currentReadOnly}
					onclick={() => void runTransfer('move')}
				>
					<FolderInput size={12} />
					Move
				</Button>
			</div>
		</div>
	</div>
{/if}
