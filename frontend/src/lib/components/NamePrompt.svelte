<script lang="ts">
	import { tick } from 'svelte';
	import { FolderPlus, FilePlus, Pencil, ChevronDown } from 'lucide-svelte';
	import type { NameDialog } from '#lib/browse/actions.svelte.js';
	import { Button, Input, Modal } from './ui/index.js';

	let {
		dialog,
		canRename,
		onChoose,
		onchange,
		onconfirm,
		onclose
	}: {
		dialog: NameDialog;
		canRename: boolean;
		onChoose: (type: NameDialog['type']) => void;
		onchange: (value: string) => void;
		onconfirm: () => void;
		onclose: () => void;
	} = $props();
	const commands = [
		{ type: 'directory', title: 'New folder', icon: FolderPlus },
		{ type: 'file', title: 'New file', icon: FilePlus },
		{ type: 'rename', title: 'Rename', icon: Pencil }
	] as const;
	const current = $derived(commands.find((c) => c.type === dialog.type) ?? commands[0]);
	let choosing = $state(false);
	let query = $state('');
	let active = $state(0);
	const results = $derived(
		commands.filter(
			(c) =>
				(c.type !== 'rename' || canRename) &&
				c.title.toLowerCase().includes(query.trim().toLowerCase())
		)
	);
	let body: HTMLDivElement;
	async function showPicker(show: boolean) {
		choosing = show;
		query = '';
		active = 0;
		await tick();
		body?.querySelector('input')?.focus();
	}
	function choose(type: NameDialog['type']) {
		if (type !== dialog.type) onChoose(type);
		void showPicker(false);
	}
	function keydown(e: KeyboardEvent) {
		if (e.isComposing) return;
		if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			void showPicker(!choosing);
		} else if (choosing && e.key === 'Escape') {
			e.preventDefault();
			void showPicker(false);
		} else if (choosing && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
			e.preventDefault();
			if (results.length)
				active = (active + (e.key === 'ArrowDown' ? 1 : -1) + results.length) % results.length;
		} else if (e.key === 'Enter') {
			e.preventDefault();
			if (choosing) {
				const selected = results[active];
				if (selected) choose(selected.type);
			} else if (!dialog.problem) onconfirm();
		}
	}
</script>

<Modal open title={current.title} {onclose}>
	{#snippet heading()}
		<button
			type="button"
			aria-label="Choose command"
			aria-expanded={choosing}
			class="flex cursor-pointer items-center gap-2 rounded-md text-sm font-medium text-text-primary hover:text-accent-icon"
			onclick={() => showPicker(!choosing)}
		>
			<current.icon size={17} />{current.title}<ChevronDown size={14} class="text-text-muted" />
		</button>
	{/snippet}
	<div bind:this={body}>
		{#if choosing}
			<Input
				label="Search commands"
				placeholder="Search commands"
				bind:value={query}
				oninput={() => {
					active = 0;
				}}
				onkeydown={keydown}
			/>
			<div class="mt-2 rounded-lg bg-surface-primary p-1">
				{#each results as command, i (command.type)}
					<button
						type="button"
						class="flex w-full cursor-pointer items-center gap-2 rounded-md px-3 py-2 text-[13px] text-text-primary hover:bg-surface-elevated aria-pressed:bg-accent/25"
						aria-pressed={active === i}
						onclick={() => choose(command.type)}
					>
						<command.icon size={16} />{command.title}
					</button>
				{:else}<p class="p-2 text-sm text-text-secondary">No commands found</p>{/each}
			</div>
		{:else}
			<div class="flex items-center gap-2">
				<Input
					label={dialog.type === 'rename' ? 'New name' : current.title + ' name'}
					value={dialog.name}
					selectOnFocus={dialog.type === 'directory' ||
					(dialog.type === 'rename' && dialog.file.isDir)
						? 'all'
						: 'basename'}
					placeholder={current.title}
					oninput={(e) => {
						if (e.target instanceof HTMLInputElement) onchange(e.target.value);
					}}
					onkeydown={keydown}
				/>
				<Button size="sm" disabled={!!dialog.problem} onclick={onconfirm}>
					{dialog.type === 'rename' ? 'Rename' : 'Create'}
				</Button>
			</div>
			{#if dialog.problem}<p class="mt-2 text-[13px] text-danger" role="alert">
					{dialog.problem}
				</p>{/if}
		{/if}
	</div>
</Modal>
