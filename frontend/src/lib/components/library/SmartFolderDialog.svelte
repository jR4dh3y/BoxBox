<script lang="ts">
	/**
	 * Saves a filter as a smart folder, from the gallery or a search; makes a new one from the
	 * gallery's own choices; or edits one: its name and what it lists.
	 */
	import { onMount, untrack } from 'svelte';
	import {
		createSmartFolder,
		updateSmartFolder,
		type LibraryQuery,
		type SmartFolder
	} from '#lib/api/library.js';
	import {
		DATE_CHOICES,
		KIND_CHOICES,
		formOf,
		queryOf,
		type FilterForm
	} from '#lib/library/filterForm.js';
	import { GalleryScopes } from '#lib/library/galleryScopes.svelte.js';
	import { savedViews } from '#lib/library/saved.svelte.js';
	import { GALLERY_SHOW, galleryQuery, type GalleryShow } from '#lib/library/galleryQuery.js';
	import ChoiceStrip from '../ui/ChoiceStrip.svelte';
	import { Button, Input, Modal, Select, Toggle } from '#lib/components/ui/index.js';

	type Mode =
		| { kind: 'create'; name: string; query: LibraryQuery }
		| { kind: 'new' }
		| { kind: 'edit'; folder: SmartFolder };

	let {
		mode,
		onclose,
		onsaved
	}: {
		mode: Mode;
		onclose: () => void;
		onsaved: (folder: SmartFolder) => void;
	} = $props();

	const start = untrack(() => mode);
	let name = $state(
		start.kind === 'create' ? start.name : start.kind === 'edit' ? start.folder.name : ''
	);
	let form = $state<FilterForm>(
		formOf(start.kind === 'create' ? start.query : start.kind === 'edit' ? start.folder.query : {})
	);
	// A new one picks as the gallery does: what it shows, and from which folder.
	let show = $state<GalleryShow>('all');
	let problem = $state<string | null>(null);
	let busy = $state(false);
	const scopes = new GalleryScopes();
	onMount(() => void scopes.refresh());

	const folderOptions = $derived.by(() => {
		const options = [
			{ value: '', label: 'All indexed folders' },
			...(scopes.folders ?? []).map((folder) => ({ value: folder.path, label: folder.name }))
		];
		// A folder saved before stays a choice, even one this list leaves out.
		if (form.scope && !options.some((option) => option.value === form.scope))
			options.push({ value: form.scope, label: form.scope.split('/').at(-1) ?? form.scope });
		return options;
	});
	const kindOptions = $derived([
		...KIND_CHOICES.map(({ value, label }) => ({ value, label })),
		...(form.kind === 'saved' ? [{ value: 'saved', label: 'As saved' }] : [])
	]);
	const dateOptions = $derived([
		...DATE_CHOICES.map(({ value, label }) => ({ value, label })),
		...(form.date === 'saved' ? [{ value: 'saved', label: 'As saved' }] : [])
	]);

	async function save() {
		if (busy) return;
		const trimmed = name.trim();
		if (!trimmed) {
			problem = 'Enter a name.';
			return;
		}
		busy = true;
		problem = null;
		try {
			const saved =
				mode.kind === 'create'
					? await createSmartFolder(trimmed, mode.query)
					: mode.kind === 'new'
						? await createSmartFolder(
								trimmed,
								galleryQuery({ show, scope: form.scope || null, text: '' })
							)
						: await updateSmartFolder(mode.folder.id, {
								name: trimmed,
								query: queryOf(form, mode.folder.query)
							});
			savedViews.edited();
			onsaved(saved);
		} catch (error) {
			problem = error instanceof Error ? error.message : 'The smart folder could not be saved.';
		} finally {
			busy = false;
		}
	}

	function setKind(value: string) {
		const kind =
			value === 'saved' ? value : KIND_CHOICES.find((choice) => choice.value === value)?.value;
		if (kind) form.kind = kind;
	}

	function setDate(value: string) {
		const date =
			value === 'saved' ? value : DATE_CHOICES.find((choice) => choice.value === value)?.value;
		if (date) form.date = date;
	}
</script>

<Modal
	open
	title={mode.kind === 'create'
		? 'Save as smart folder'
		: mode.kind === 'new'
			? 'New smart folder'
			: 'Edit smart folder'}
	{onclose}
>
	<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
	<form
		class="flex flex-col gap-3 text-[13px]"
		onsubmit={(event) => {
			event.preventDefault();
			void save();
		}}
		onkeydown={(event) => {
			if (event.key === 'Enter' && event.target instanceof HTMLInputElement) {
				event.preventDefault();
				void save();
			}
		}}
	>
		<label class="flex flex-col gap-1.5 text-text-secondary">
			<span>Name</span>
			<Input bind:value={name} selectOnFocus="all" />
		</label>
		{#if mode.kind === 'new'}
			<ChoiceStrip
				label="Show"
				options={GALLERY_SHOW}
				value={show}
				onchange={(value) => (show = value)}
			/>
			<label class="flex flex-col gap-1.5 text-text-secondary">
				<span>Folder</span>
				<Select
					label="Folder"
					value={form.scope}
					options={folderOptions}
					onchange={(value) => (form.scope = value)}
				/>
			</label>
		{:else if mode.kind === 'edit'}
			<label class="flex flex-col gap-1.5 text-text-secondary">
				<span>Words</span>
				<Input bind:value={form.text} />
			</label>
			<div class="grid gap-3 sm:grid-cols-2">
				<label class="flex flex-col gap-1.5 text-text-secondary">
					<span>Kind</span>
					<Select label="Kind" value={form.kind} options={kindOptions} onchange={setKind} />
				</label>
				<label class="flex flex-col gap-1.5 text-text-secondary">
					<span>Date</span>
					<Select label="Date" value={form.date} options={dateOptions} onchange={setDate} />
				</label>
			</div>
			<label class="flex flex-col gap-1.5 text-text-secondary">
				<span>Folder</span>
				<Select
					label="Folder"
					value={form.scope}
					options={folderOptions}
					onchange={(value) => (form.scope = value)}
				/>
			</label>
			<div class="flex min-h-11 items-center justify-between gap-2 text-text-primary">
				<span>Include hidden files</span>
				<Toggle
					checked={form.includeHidden}
					label="Include hidden files"
					showLabel={false}
					onchange={(checked) => (form.includeHidden = checked)}
				/>
			</div>
		{/if}
		{#if problem}<p class="m-0 text-xs text-danger" role="alert">{problem}</p>{/if}
	</form>
	{#snippet footer()}
		<Button variant="secondary" size="sm" onclick={onclose}>Cancel</Button>
		<Button variant="primary" size="sm" disabled={busy} onclick={() => void save()}>Save</Button>
	{/snippet}
</Modal>
