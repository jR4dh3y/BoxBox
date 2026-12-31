<script lang="ts">
	/**
	 * Touch selection's two bars, as phone file managers show them: the top one counts the
	 * selection and ends it, the bottom one acts on it.
	 */
	import type { Listing } from '#lib/browse/browsePlace.js';
	import { CheckCheck, Ellipsis, SquareTerminal, X } from 'lucide-svelte';
	import type { FileInfo } from '#lib/api/files.js';
	import LoadError from '#lib/components/LoadError.svelte';
	import {
		clipboardHint,
		sameSelection,
		selectionButtons,
		type SelectionAction
	} from '#lib/browse/selectionBar.js';
	import { toastStore } from '#lib/stores/toast.svelte.js';

	let {
		placement,
		selected,
		total,
		canPaste,
		canCreate,
		readOnly,
		listing = 'folder',
		favoritePaths,
		onSelectAll,
		onPalette,
		onClear,
		onAction
	}: {
		placement: 'top' | 'bottom';
		selected: FileInfo[];
		/** Items in the view, for Select all. */
		total: number;
		canPaste: boolean;
		canCreate: boolean;
		readOnly: boolean;
		listing?: Listing;
		favoritePaths: Set<string>;
		onSelectAll: () => void;
		onPalette: () => void;
		onClear: () => void;
		onAction: (action: string, items: FileInfo[]) => Promise<boolean>;
	} = $props();

	let menu = $state<{ x: number; y: number } | null>(null);
	const buttons = $derived(selectionButtons(selected, readOnly));

	async function run(action: SelectionAction) {
		const items = selected;
		// Report success only once the command ran: the first waits for the actions code to load.
		if (!(await onAction(action, items))) return;
		if (action !== 'copy' && action !== 'cut') return;
		toastStore.info(clipboardHint(action, items.length));
		// The paste happens in another folder, so selecting here is over, unless picks changed meanwhile.
		if (sameSelection(items, selected)) onClear();
	}

	const iconButton =
		'flex h-10 w-10 shrink-0 items-center justify-center rounded-full text-text-secondary active:bg-surface-tertiary';
</script>

{#if placement === 'top'}
	<div
		class="browse-chrome flex h-full items-center gap-2 border-b border-border-secondary bg-surface-primary px-1.5"
	>
		<button type="button" class={iconButton} aria-label="Cancel selection" onclick={onClear}>
			<X size={20} />
		</button>
		<span class="min-w-0 flex-1 truncate text-[15px] font-medium text-text-primary" role="status">
			{selected.length} selected
		</span>
		<button
			type="button"
			class={iconButton}
			aria-label="Command palette"
			aria-haspopup="dialog"
			onclick={onPalette}
		>
			<SquareTerminal size={20} />
		</button>
		<button
			type="button"
			class="{iconButton} disabled:text-text-disabled"
			aria-label="Select all"
			title="Select all"
			disabled={selected.length === total}
			onclick={onSelectAll}
		>
			<CheckCheck size={20} />
		</button>
	</div>
{:else}
	<div
		class="browse-chrome flex items-stretch justify-around border-t border-border-secondary bg-surface-primary pb-[env(safe-area-inset-bottom)]"
		role="toolbar"
		aria-label="Selected items"
	>
		{#each buttons as button (button.id)}
			{@const Icon = button.icon}
			<button
				type="button"
				class="flex min-w-14 flex-1 flex-col items-center gap-0.5 py-2 text-[11px] text-text-secondary active:bg-surface-tertiary disabled:text-text-disabled"
				disabled={button.disabled}
				onclick={() => void run(button.id)}
			>
				<Icon size={20} />
				{button.label}
			</button>
		{/each}
		<button
			type="button"
			class="flex min-w-14 flex-1 flex-col items-center gap-0.5 py-2 text-[11px] text-text-secondary active:bg-surface-tertiary"
			aria-haspopup="menu"
			aria-expanded={menu !== null}
			onclick={(event) => {
				const bounds = event.currentTarget.getBoundingClientRect();
				menu = { x: bounds.right, y: bounds.top };
			}}
		>
			<Ellipsis size={20} />
			More
		</button>
	</div>
{/if}

{#if menu}
	{#await import('./FileContextMenu.svelte') then { default: FileContextMenu }}
		<FileContextMenu
			items={selected}
			{canPaste}
			{favoritePaths}
			{canCreate}
			{readOnly}
			{listing}
			x={menu.x}
			y={menu.y}
			onSelect={(action) => void onAction(action, selected)}
			onClose={() => (menu = null)}
		/>
	{:catch}
		<LoadError label="selection menu" onClose={() => (menu = null)} />
	{/await}
{/if}
