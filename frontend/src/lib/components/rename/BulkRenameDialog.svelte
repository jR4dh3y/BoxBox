<script lang="ts">
	/**
	 * Rename many items with one pattern. The preview shows every new name and what stops one;
	 * a conflict blocks the batch until it is resolved.
	 */
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { CalendarDays, CaseSensitive, ChevronDown, FileText, Hash, Replace } from 'lucide-svelte';
	import type { FileInfo } from '#lib/api/files.js';
	import { BulkRename, RENAME_LIMIT } from '#lib/rename/bulkRename.svelte.js';
	import type { DateSource, Token } from '#lib/rename/pattern.js';
	import { problemWord } from '#lib/rename/preview.js';
	import { Button, Modal } from '#lib/components/ui/index.js';
	import ContextMenu from '../ui/ContextMenu.svelte';
	import PatternField from './PatternField.svelte';
	import TokenEditor from './TokenEditor.svelte';

	let {
		items,
		namesIn,
		onclose,
		onrenamed
	}: {
		items: FileInfo[];
		/** Every name in a folder, when its listing is held. */
		namesIn: (folder: string) => string[] | null;
		onclose: () => void;
		/** The new paths, for the selection. */
		onrenamed: (paths: string[]) => void;
	} = $props();

	const bulk = new BulkRename(
		untrack(() => items),
		(folder) => namesIn(folder)
	);
	onMount(() => {
		void bulk.readContents();
		void field?.focusCaret();
	});
	onDestroy(() => bulk.dispose());

	let field = $state<PatternField | null>(null);
	let editing = $state<{ index: number; anchor: DOMRect } | null>(null);
	let dateMenu = $state<{ x: number; y: number } | null>(null);
	const sample = $derived(bulk.named[0]);
	const editedToken = $derived.by(() => {
		const part = editing ? bulk.pattern[editing.index] : undefined;
		return part && part.kind !== 'text' ? part : null;
	});
	const digits = Math.max(3, String(untrack(() => items.length)).length);

	async function insert(token: Token, edit = false) {
		bulk.insert(token);
		const index = bulk.caret.part - 1;
		if (!edit) return field?.focusCaret();
		// Find and replace and Case open their settings at once; they do nothing until set.
		await tick();
		const anchor = field?.chipBounds(index);
		if (anchor) editing = { index, anchor };
	}

	function insertDate(source: DateSource) {
		void insert({ kind: 'date', source, format: 'YYYY-MM-DD' });
	}

	async function rename() {
		const paths = await bulk.apply();
		if (paths) onrenamed(paths);
	}

	// The preview draws only the rows in view, so thousands of items stay quick. A phone's rows
	// hold the old name under the new one.
	let wide = $state(true);
	onMount(() => {
		const query = matchMedia('(min-width: 640px)');
		wide = query.matches;
		const change = () => (wide = query.matches);
		query.addEventListener('change', change);
		return () => query.removeEventListener('change', change);
	});
	const ROW = $derived(wide ? 32 : 44);
	let scrollTop = $state(0);
	let viewHeight = $state(320);
	const first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 4));
	const shown = $derived(bulk.rows.slice(first, first + Math.ceil(viewHeight / ROW) + 8));
	const count = $derived(bulk.request.length);
</script>

<Modal open size="xl" title={`Rename ${items.length.toLocaleString('en-US')} items`} {onclose}>
	<div class="flex flex-col gap-3">
		<PatternField
			bind:this={field}
			{bulk}
			{sample}
			onToken={(index, anchor) => (editing = { index, anchor })}
		/>
		<div class="flex flex-wrap gap-1.5">
			<Button
				variant="secondary"
				size="sm"
				onclick={() => void insert({ kind: 'number', start: 1, step: 1, digits })}
			>
				<Hash size={13} />Number
			</Button>
			<Button
				variant="secondary"
				size="sm"
				onclick={(event) => {
					if (!(event.currentTarget instanceof HTMLElement)) return;
					const bounds = event.currentTarget.getBoundingClientRect();
					dateMenu = { x: bounds.left, y: bounds.bottom + 4 };
				}}
			>
				<CalendarDays size={13} />Date<ChevronDown size={13} />
			</Button>
			<Button variant="secondary" size="sm" onclick={() => void insert({ kind: 'name' })}>
				<FileText size={13} />Old name
			</Button>
			<Button
				variant="secondary"
				size="sm"
				onclick={() => void insert({ kind: 'replace', find: '', replace: '', regex: false }, true)}
			>
				<Replace size={13} />Find and replace
			</Button>
			<Button
				variant="secondary"
				size="sm"
				onclick={() => void insert({ kind: 'case', mode: 'lower' }, true)}
			>
				<CaseSensitive size={13} />Case
			</Button>
		</div>

		{#if bulk.problem}
			<p class="m-0 text-xs text-danger" role="alert">{bulk.problem}</p>
		{:else if bulk.tooMany}
			<p class="m-0 text-xs text-danger" role="alert">
				Rename up to {RENAME_LIMIT.toLocaleString('en-US')} items at once.
			</p>
		{/if}

		<div class="flex flex-col text-[13px]" role="table" aria-label="New names">
			<div
				class="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_8rem] gap-3 border-b border-border-secondary px-1 pb-1.5 text-xs text-text-secondary max-sm:hidden"
				role="row"
			>
				<span role="columnheader">Name</span>
				<span role="columnheader">New name</span>
				<span role="columnheader" class="sr-only">Problem</span>
			</div>
			<div
				class="max-h-[45vh] min-h-24 overflow-y-auto"
				bind:clientHeight={viewHeight}
				onscroll={(event) => (scrollTop = event.currentTarget.scrollTop)}
				role="rowgroup"
			>
				<div class="relative" style:height="{bulk.rows.length * ROW}px">
					{#each shown as row, offset (row.path)}
						{@const word = row.problem ? problemWord(row.problem) : null}
						<div
							class="absolute inset-x-0 grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_8rem] items-center gap-3 px-1 max-sm:grid-cols-[minmax(0,1fr)_7rem] max-sm:gap-2"
							style:top="{(first + offset) * ROW}px"
							style:height="{ROW}px"
							role="row"
						>
							<span class="truncate text-text-secondary max-sm:hidden" role="cell" title={row.name}>
								{row.name}
							</span>
							<span class="flex min-w-0 flex-col" role="cell">
								<span
									class="truncate {row.changed ? 'text-text-primary' : 'text-text-secondary'}"
									title={row.newName}
								>
									{row.newName}
								</span>
								<span class="truncate text-xs text-text-muted sm:hidden" title={row.name}>
									{row.name}
								</span>
							</span>
							<span
								class="truncate text-right text-xs {word?.tone === 'danger'
									? 'text-danger'
									: 'text-warning'}"
								role="cell"
								title={row.problem?.kind === 'invalid' ? row.problem.message : word?.text}
							>
								{word?.text ?? ''}
							</span>
						</div>
					{/each}
				</div>
			</div>
		</div>
	</div>
	{#snippet footer()}
		<div class="mr-auto flex min-w-0 flex-col justify-center text-xs">
			{#if bulk.phase.kind === 'failed'}
				<span class="text-danger" role="alert">{bulk.phase.message}</span>
			{:else}
				{#each bulk.summary as line (line.text)}
					<span class={line.tone === 'danger' ? 'text-danger' : 'text-warning'}>{line.text}</span>
				{/each}
			{/if}
		</div>
		<Button variant="secondary" size="sm" onclick={onclose}>Cancel</Button>
		<Button
			variant="primary"
			size="sm"
			disabled={count === 0 ||
				bulk.problem !== null ||
				bulk.tooMany ||
				bulk.phase.kind === 'renaming'}
			onclick={() => void rename()}
		>
			Rename {count.toLocaleString('en-US')}
		</Button>
	{/snippet}
</Modal>

{#if dateMenu}
	<ContextMenu
		items={[
			{ id: 'taken', label: 'Date taken' },
			{ id: 'modified', label: 'Date modified' }
		]}
		x={dateMenu.x}
		y={dateMenu.y}
		onSelect={(id) => insertDate(id === 'modified' ? 'modified' : 'taken')}
		onClose={() => {
			dateMenu = null;
			void field?.focusCaret();
		}}
	/>
{/if}

{#if editing && editedToken}
	{@const index = editing.index}
	<TokenEditor
		token={editedToken}
		anchor={editing.anchor}
		{sample}
		onchange={(token) => bulk.edit(index, token)}
		onremove={() => {
			bulk.remove(index);
			editing = null;
			void field?.focusCaret();
		}}
		onclose={() => {
			editing = null;
			void field?.focusCaret();
		}}
	/>
{/if}
