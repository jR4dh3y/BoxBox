<script lang="ts">
	import { onMount, tick } from 'svelte';
	import {
		ChevronDown,
		ChevronLeft,
		CornerDownLeft,
		FolderOpen,
		LoaderCircle,
		Search,
		SearchX
	} from 'lucide-svelte';
	import { usePalette, type PaletteProps } from '#lib/browse/palette/palette.svelte.js';
	import { labelParts, rowId, scopes } from '#lib/browse/palette/rows.js';
	import { summarizeSelection } from '#lib/browse/details.js';
	import { formatFileSize } from '#lib/utils/format.js';
	import { getFileIcon } from '#lib/utils/fileTypes.js';
	import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';

	const props: PaletteProps = $props();
	const palette = usePalette(
		() => props,
		() => {
			dialog.close();
			props.onClose();
		}
	);
	const { lookup } = palette;
	const waiting = createDelayedFlag(() => palette.running, 200);
	let dialog: HTMLDialogElement;
	let field = $state<HTMLInputElement>();
	let results = $state<HTMLDivElement>();
	const active = $derived(palette.active);
	const review = $derived(palette.review);
	const grouped = $derived(palette.rows.some((row) => row.group !== palette.rows[0].group));
	const alert = $derived(
		palette.error ||
			lookup.unavailable ||
			(lookup.matches.failed.length
				? 'Could not search ' + lookup.matches.failed.slice(0, 3).join(', ') + '.'
				: '')
	);
	const segments = {
		All: { left: 0, width: 32 },
		Files: { left: 34, width: 42 },
		Places: { left: 78, width: 54 },
		Actions: { left: 134, width: 60 }
	};
	const thumb = $derived(segments[palette.scope]);

	onMount(() => {
		dialog.showModal();
		field?.focus();
		// A phone's software keyboard can cover the layout viewport.
		const viewport = window.visualViewport;
		if (!viewport) return;
		const resize = () => dialog.style.setProperty('--visible-height', viewport.height + 'px');
		resize();
		viewport.addEventListener('resize', resize);
		return () => viewport.removeEventListener('resize', resize);
	});
	$effect(() => {
		const list = results;
		const index = palette.index;
		if (!list) return;
		if (index === 0 && active) list.scrollTop = 0;
		else list.querySelector(`#command-option-${index}`)?.scrollIntoView({ block: 'nearest' });
	});
	$effect(() => {
		if (review) dialog.querySelector<HTMLElement>('[data-initial]')?.focus();
		else field?.focus();
	});

	function keydown(event: KeyboardEvent) {
		event.stopPropagation();
		if (event.isComposing) return;
		if (
			event.key === 'Escape' ||
			((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k')
		) {
			event.preventDefault();
			palette.close();
			return;
		}
		if (event.target !== field) return;
		switch (event.key) {
			case 'ArrowDown':
				palette.step(1);
				break;
			case 'ArrowUp':
				palette.step(-1);
				break;
			case 'PageUp':
				palette.step(-7);
				break;
			case 'PageDown':
				palette.step(7);
				break;
			case 'Enter':
				if (!event.repeat) void palette.choose(active, event.altKey);
				break;
			default:
				return;
		}
		event.preventDefault();
	}

	async function changeScope(scope: typeof palette.scope) {
		palette.filter(palette.text, scope);
		await tick();
		field?.focus();
	}
	const keyClass =
		'shrink-0 rounded bg-surface-tertiary px-[5px] py-px font-sans text-[11px] leading-4 text-text-secondary';
</script>

<dialog
	bind:this={dialog}
	aria-label="Command palette"
	class="fixed inset-x-0 top-[min(10dvh,72px)] mx-auto my-0 max-h-none w-[min(580px,calc(100%-24px))] max-w-none overflow-hidden rounded-xl border border-border-primary bg-surface-primary p-0 text-[13px] text-text-primary shadow-2xl backdrop:bg-black/45 max-sm:top-3 pointer-coarse:top-3"
	onkeydown={keydown}
	oncancel={(event) => {
		event.preventDefault();
		palette.close();
	}}
	onpointerdown={(event) => {
		if (event.target === dialog) palette.close();
	}}
>
	<div
		class="flex max-h-[min(420px,72dvh)] flex-col max-sm:max-h-[min(420px,calc(var(--visible-height,100dvh)-26px))] pointer-coarse:max-h-[min(420px,calc(var(--visible-height,100dvh)-26px))]"
	>
		<div
			class="flex min-h-[49px] shrink-0 items-center border-b border-border-secondary bg-surface-primary {review
				? 'gap-1.5 px-2 py-1.5 max-sm:px-1'
				: 'gap-2 py-2 pr-2 pl-4 max-sm:pl-3'}"
		>
			{#if review}
				{@const destructive =
					review.id === 'delete' || (review.id === 'paste' && review.operation === 'cut')}
				{@const summary = summarizeSelection(review.items)}
				<button
					type="button"
					aria-label="Back"
					title="Back"
					disabled={palette.running}
					data-initial={destructive ? '' : undefined}
					class="app-button mx-0.5 shrink-0 focus-visible:outline-1 focus-visible:outline-offset-1"
					data-variant="ghost"
					data-size="icon"
					onclick={palette.back}
				>
					<ChevronLeft size={16} />
				</button>
				<div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-1.5">
					<h2 class="m-0 text-sm font-semibold">
						{summary.count === 1
							? summary.folders
								? '1 folder'
								: '1 file'
							: `${summary.count} items`}
					</h2>
					{#if review.detail}
						<span class="max-h-16 min-w-0 overflow-y-auto text-xs break-all text-text-secondary">
							{review.detail}
						</span>
					{:else if !summary.folders}
						<span class="text-xs text-text-secondary max-sm:hidden">
							· {formatFileSize(summary.bytes)}
						</span>
					{/if}
				</div>
				{#if waiting.value}
					<LoaderCircle
						size={16}
						class="shrink-0 text-accent-icon motion-safe:animate-spin"
						aria-label="Loading"
						role="status"
					/>
				{/if}
				<button
					type="button"
					disabled={palette.running || !!lookup.reason}
					data-initial={destructive ? undefined : ''}
					class="app-button mx-0.5 shrink-0 focus-visible:outline-1 focus-visible:outline-offset-1"
					data-variant={destructive ? 'danger' : 'primary'}
					data-size="sm"
					onclick={palette.confirm}
				>
					{review.label}
				</button>
			{:else}
				<div class="flex h-8 min-w-0 flex-1 items-center gap-2.5 pointer-coarse:h-9">
					{#if waiting.value || lookup.loading}<LoaderCircle
							size={16}
							class="shrink-0 text-accent-icon motion-safe:animate-spin"
							aria-label="Loading"
							role="status"
						/>{:else}<Search size={16} class="shrink-0 text-text-secondary" />{/if}
					<input
						bind:this={field}
						role="combobox"
						aria-label="Search files, places and actions"
						aria-controls="command-results"
						aria-autocomplete="list"
						aria-expanded="true"
						aria-activedescendant={active ? 'command-option-' + palette.index : undefined}
						autocomplete="off"
						autocapitalize="off"
						spellcheck={false}
						placeholder="Search"
						enterkeyhint="go"
						class="min-w-0 flex-1 border-0 bg-transparent p-0 text-sm leading-6 text-text-primary placeholder:text-text-muted focus:ring-0 focus:outline-none max-sm:text-base"
						value={palette.text}
						readonly={palette.running}
						oninput={(event) => palette.filter(event.currentTarget.value)}
					/>
				</div>
				<div
					class="relative hidden shrink-0 gap-0.5 self-stretch rounded-lg border border-border-primary bg-surface-secondary p-0.5 min-[540px]:flex"
					role="group"
					aria-label="Search in"
				>
					<span
						aria-hidden="true"
						class="pointer-events-none absolute inset-y-0.5 left-0.5 rounded-md bg-surface-elevated shadow-sm motion-safe:transition-[translate,width] motion-safe:duration-150 motion-safe:ease-in-out"
						style:translate={thumb.left + 'px'}
						style:width={thumb.width + 'px'}
					></span>
					{#each scopes as scope (scope)}
						<button
							type="button"
							aria-pressed={palette.scope === scope}
							style:width={segments[scope].width + 'px'}
							class="relative cursor-pointer rounded-md text-xs font-medium {palette.scope === scope
								? 'text-text-primary'
								: 'text-text-secondary hover:bg-surface-tertiary'}"
							onclick={() => void changeScope(scope)}
						>
							{scope}
						</button>
					{/each}
				</div>
				<div class="relative flex shrink-0 self-stretch min-[540px]:hidden">
					<select
						aria-label="Search in"
						class="cursor-pointer appearance-none rounded-lg border border-border-primary bg-surface-secondary bg-none py-0 pr-7 pl-3 text-xs font-medium text-text-primary"
						value={palette.scope}
						onchange={(event) => void changeScope(scopes[event.currentTarget.selectedIndex])}
					>
						{#each scopes as scope (scope)}<option value={scope}>{scope}</option>{/each}
					</select>
					<ChevronDown
						class="pointer-events-none absolute top-1/2 right-2 -translate-y-1/2"
						size={14}
					/>
				</div>
			{/if}
			<button
				type="button"
				class="hidden h-9 shrink-0 cursor-pointer items-center px-1 text-xs font-medium text-text-secondary hover:text-text-primary pointer-coarse:flex"
				aria-label="Close command palette"
				onclick={palette.close}
			>
				Close
			</button>
		</div>
		{#if alert}
			<div
				role="alert"
				class="flex items-center gap-3 border-b border-border-secondary bg-surface-secondary px-5 py-2.5 text-xs"
			>
				<span class="min-w-0 flex-1 break-words">
					{alert}
				</span>
				{#if lookup.unavailable || lookup.matches.failed.length}
					<button
						class="app-button"
						data-variant="secondary"
						data-size="sm"
						onclick={lookup.reconnect}
					>
						Retry
					</button>
				{/if}
			</div>
		{/if}

		{#if review}
			<ul class="m-0 min-h-0 list-none overflow-y-auto px-4 py-1.5">
				{#each review.items.slice(0, 50) as item (item.path)}
					{@const Icon = getFileIcon(item.name, item.isDir)}
					<li
						class="flex h-[34px] items-center gap-2.5 border-b border-border-secondary last:border-b-0"
					>
						<Icon size={16} class="shrink-0 text-text-secondary" />
						<span class="min-w-0 truncate" title={item.path}>{item.name}</span>
						<span
							class="ml-auto max-w-[48%] truncate text-xs text-text-secondary"
							title={item.path}
						>
							{item.path.slice(0, -(item.name.length + 1))}
						</span>
					</li>
				{/each}
				{#if review.items.length > 50}<li class="py-2 text-text-secondary">
						and {review.items.length - 50} more
					</li>{/if}
			</ul>
		{:else}
			<div
				bind:this={results}
				id="command-results"
				role="listbox"
				aria-label="Results"
				aria-busy={lookup.pending}
				class="min-h-0 overflow-y-auto overscroll-contain p-1.5"
				class:hidden={!!alert && !active}
			>
				{#each palette.rows as row, index (rowId(row))}
					{@const current = index === palette.index}
					{@const Icon = row.icon}
					{@const detail = row.reason
						? current && row.reason !== lookup.unavailable && row.reason
						: row.detail !== row.label && row.detail}
					{@const selection =
						index === 0 && row.group === 'Selection' && props.selectedItems.length > 0}
					{#if selection || (grouped && (index === 0 || palette.rows[index - 1].group !== row.group))}
						<div
							class="flex h-6 items-center px-2.5 text-xs font-medium text-text-secondary"
							aria-hidden="true"
						>
							{#if selection}
								{props.selectedItems.length} selected
							{:else}
								{row.group}
							{/if}
						</div>
					{/if}
					<button
						id="command-option-{index}"
						role="option"
						aria-selected={current}
						aria-disabled={!!row.reason}
						title={!current && row.reason ? row.reason : undefined}
						tabindex="-1"
						type="button"
						class="flex min-h-8 w-full items-center gap-2.5 rounded-md px-2.5 py-1 text-left pointer-coarse:min-h-11 {current
							? 'bg-[color-mix(in_srgb,var(--color-accent-base)_30%,#15171c)]'
							: 'hover:bg-surface-tertiary'} {row.reason ? 'cursor-default' : 'cursor-pointer'}"
						class:text-text-secondary={!!row.reason && !current}
						onmousedown={(event) => event.preventDefault()}
						onclick={() => void palette.choose(row)}
					>
						<Icon
							size={16}
							class="shrink-0 {current && !row.reason
								? 'text-text-primary'
								: 'text-text-secondary'}"
						/>
						<span
							class="flex min-w-0 flex-1 {row.reason
								? 'flex-col'
								: 'items-center gap-2 max-sm:flex-col max-sm:items-start max-sm:gap-0'}"
						>
							<span class="max-w-full truncate" title={row.reason ? undefined : row.label}>
								{#each labelParts(row.label, row.reason ? '' : palette.text) as part, i (i)}{#if i % 2}<mark
											class="bg-transparent font-semibold text-search-match"
										>
											{part}
										</mark>{:else}{part}{/if}{/each}
							</span>
							{#if detail}
								<span
									class="text-xs {current ? 'text-text-primary' : 'text-text-secondary'} {row.reason
										? ''
										: 'max-w-[48%] truncate max-sm:max-w-full'}"
									title={detail}
								>
									{detail}
								</span>
							{/if}
						</span>
						{#if row.shortcut}<kbd class={keyClass + ' max-sm:hidden pointer-coarse:hidden'}>
								{row.shortcut}
							</kbd>
						{:else if current && !row.reason && row.target.kind !== 'file'}<CornerDownLeft
								size={14}
								class="shrink-0 text-text-primary pointer-coarse:hidden"
							/>{/if}
					</button>
				{:else}
					<div
						class="flex min-h-20 flex-col items-center justify-center gap-2 px-4 py-3 text-center text-text-secondary"
					>
						{#if !lookup.pending && !alert}
							<SearchX size={23} />
							<span>
								{palette.scope === 'Files' && palette.text.trim().length < 2
									? 'Type two characters to find files.'
									: 'No matches'}
							</span>
						{/if}
					</div>
				{/each}
				{#if lookup.matches.more}<p class="px-3 py-2 text-xs text-text-secondary">
						Refine your search to see more files.
					</p>{/if}
			</div>
			{#if active?.target.kind === 'file'}
				<div
					class="flex h-9 shrink-0 items-center justify-between gap-3 border-t border-border-secondary px-4 text-xs text-text-secondary pointer-coarse:h-11"
				>
					{#if active.target.reveal}
						<button
							class="flex h-full cursor-pointer items-center gap-1.5 hover:text-text-primary"
							type="button"
							aria-label="Show in folder"
							onclick={() => void palette.choose(active, true)}
						>
							<FolderOpen size={14} /> Show in folder
							<kbd class={keyClass + ' max-sm:hidden pointer-coarse:hidden'}>Alt+Enter</kbd>
						</button>
					{:else}<span>Containing folder isn’t shared</span>{/if}
					<button
						type="button"
						class="flex h-full cursor-pointer items-center gap-1.5 text-text-primary hover:text-accent-icon"
						onclick={() => void palette.choose(active)}
					>
						Open <CornerDownLeft size={14} class="pointer-coarse:hidden" />
					</button>
				</div>
			{/if}
		{/if}
	</div>
</dialog>
