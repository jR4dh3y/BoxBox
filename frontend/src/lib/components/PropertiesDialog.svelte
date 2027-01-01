<script lang="ts">
	/**
	 * Properties of one item or several: what they are and where, how much they hold with their
	 * folders walked, and the owner, group and dates the server keeps. Values can be selected.
	 * One item's permissions can be changed where the server offers it.
	 */
	import { File, Folder, Files } from 'lucide-svelte';
	import { onMount } from 'svelte';
	import type { FileInfo } from '#lib/api/files.js';
	import { getProperties, type SelectionProperties } from '#lib/api/properties.js';
	import { parentFolder } from '#lib/browse/details.js';
	import { formatFileSize } from '#lib/utils/format.js';
	import { fullDate } from '#lib/utils/dateFormat.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { getFileTypeDescription } from '#lib/utils/fileTypes.js';
	import { Modal } from '#lib/components/ui/index.js';
	import PermissionRows from './PermissionRows.svelte';

	let {
		items,
		locationLabel,
		onclose
	}: {
		items: readonly FileInfo[];
		/** A path as the path bar names it. */
		locationLabel: (path: string) => string;
		onclose: () => void;
	} = $props();

	type Totals =
		| { kind: 'loading' }
		| { kind: 'ready'; value: SelectionProperties }
		| { kind: 'failed'; message: string };
	let totals = $state<Totals>({ kind: 'loading' });

	onMount(() => {
		const request = new AbortController();
		getProperties(
			items.map((item) => item.path),
			request.signal
		).then(
			(value) => (totals = { kind: 'ready', value }),
			(error: unknown) => {
				if (!request.signal.aborted)
					totals = {
						kind: 'failed',
						message: error instanceof Error ? error.message : 'Could not read them'
					};
			}
		);
		return () => request.abort();
	});

	const counted = (count: number, noun: string) => `${count} ${noun}${count === 1 ? '' : 's'}`;
	const only = $derived(items.length === 1 ? items[0] : undefined);
	const parents = $derived(new Set(items.map((item) => parentFolder(item.path))));
	const described = $derived(only && totals.kind === 'ready' ? totals.value.items[0] : undefined);
	/** Replaces the Owner, Group and Permissions rows once the server describes them. */
	const permissions = $derived(described?.permissions ?? null);
	/** One value when every item shares it, else none. */
	function shared(pick: (index: number) => string | null): string | null {
		if (totals.kind !== 'ready') return null;
		const values = new Set(totals.value.items.map((_, index) => pick(index)));
		const [value] = values;
		return values.size === 1 && value ? value : null;
	}

	const rows = $derived.by(() => {
		const list: [string, string][] = [];
		if (only) {
			list.push(['Type', only.isDir ? 'Folder' : getFileTypeDescription(only.name)]);
		} else {
			const folders = items.filter((item) => item.isDir).length;
			list.push([
				'Selected',
				`${counted(items.length - folders, 'file')}, ${counted(folders, 'folder')}`
			]);
		}

		if (totals.kind === 'loading') {
			list.push([only?.isDir || !only ? 'Contains' : 'Size', 'Counting…']);
		} else if (totals.kind === 'failed') {
			list.push(['Contains', totals.message]);
		} else {
			const { files, folders, bytes, complete } = totals.value;
			const atLeast = complete ? '' : 'at least ';
			// The selected folders themselves are not inside the selection.
			const inside = folders - items.filter((item) => item.isDir).length;
			list.push(['Size', `${atLeast}${formatFileSize(bytes)}`]);
			if (!only || only.isDir)
				list.push([
					'Contains',
					`${atLeast}${counted(files, 'file')}, ${counted(inside, 'folder')}`
				]);
		}
		const [parent] = parents;
		if (parents.size === 1 && parent !== undefined) list.push(['Location', locationLabel(parent)]);
		if (only) {
			const format = settingsStore.current.dateFormat;
			list.push(['Modified', fullDate(only.modTime, format)]);
			const item = totals.kind === 'ready' ? totals.value.items[0] : undefined;
			if (item?.accessed) list.push(['Accessed', fullDate(item.accessed, format)]);
			if (item?.changed) list.push(['Changed', fullDate(item.changed, format)]);
		}
		const owner = shared((index) =>
			totals.kind === 'ready' ? (totals.value.items[index]?.owner ?? null) : null
		);
		const group = shared((index) =>
			totals.kind === 'ready' ? (totals.value.items[index]?.group ?? null) : null
		);
		if (permissions) return list;
		if (owner) list.push(['Owner', owner]);
		if (group) list.push(['Group', group]);
		if (only) list.push(['Permissions', only.permissions]);
		return list;
	});
</script>

<Modal
	open
	title={only?.name ?? `Properties of ${items.length} items`}
	label={only ? `Properties of ${only.name}` : undefined}
	{onclose}
>
	{#snippet heading()}
		{@const Icon = only ? (only.isDir ? Folder : File) : Files}
		<h2 class="flex min-w-0 items-center gap-2 text-sm font-medium text-text-primary">
			<Icon size={17} class="shrink-0 text-text-secondary" /><span
				class="truncate select-text"
				title={only?.name}
			>
				{only?.name ?? `Properties of ${items.length} items`}
			</span>
		</h2>
	{/snippet}
	<dl class="m-0 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 gap-y-2.5 text-[13px] sm:gap-x-4">
		{#each rows as [label, value] (label)}
			{#if label === 'Modified' || label === 'Owner' || (label === 'Permissions' && !rows.some(([k]) => k === 'Owner'))}<div
					class="col-span-2 border-t border-border-secondary"
				></div>{/if}
			<dt class="text-text-secondary">{label}</dt>
			<dd
				class="m-0 text-right break-all text-text-primary select-text {label === 'Permissions'
					? 'font-mono'
					: ''}"
			>
				{value}
			</dd>
		{/each}
		{#if only && described && permissions}
			<div class="col-span-2 border-t border-border-secondary"></div>
			<PermissionRows
				path={only.path}
				isDir={only.isDir}
				{permissions}
				owner={described.owner}
				group={described.group}
			/>
		{/if}
	</dl>
</Modal>
