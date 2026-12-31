<script lang="ts">
	import { isMiddleButton, openInNewTab } from '#lib/browse/newTab.js';
	import type { MountPoint } from '#lib/api/files.js';
	import { Home } from 'lucide-svelte';
	import { tick } from 'svelte';
	import LoadError from '#lib/components/LoadError.svelte';
	import { rootLabel } from '#lib/browse/rootLabel.js';
	import type { FileDropTarget } from '#lib/browse/fileDrag.js';
	import { foldCrumbs } from '#lib/browse/foldCrumbs.js';
	import type { Place } from '#lib/browse/placeMenu.js';

	let {
		pathSegments = [],
		roots = [],
		serverName,
		pageTitle = null,
		onNavigate,
		dropTarget,
		onPlaceMenu,
		includeHiddenSuggestions = false
	}: {
		pathSegments?: string[];
		roots?: MountPoint[];
		serverName?: string;
		/** Shown instead of the path while the pane shows a page rather than a folder. */
		pageTitle?: string | null;
		onNavigate?: (path: string) => void;
		/** Crumbs take dropped files, and open when a drag rests on them. */
		dropTarget?: FileDropTarget;
		/** Right-click on a crumb: its place menu. */
		onPlaceMenu?: (place: Place, x: number, y: number) => void;
		includeHiddenSuggestions?: boolean;
	} = $props();

	const breadcrumbs = $derived.by(() => {
		const path = pathSegments.join('/');
		const root = roots.find((root) => path === root.name || path.startsWith(`${root.name}/`));
		if (root) {
			const label = root.label ?? root.name;
			const suffix = path.slice(root.name.length).split('/').filter(Boolean);
			return [
				...(root.serverName
					? [{ label: root.serverName, path: pathSegments.slice(0, 2).join('/') }]
					: []),
				{ label, path: root.name },
				...suffix.map((label, index) => ({
					label,
					path: `${root.name}/${suffix.slice(0, index + 1).join('/')}`
				}))
			];
		}
		return pathSegments[0] === '@remote'
			? [
					{ label: serverName ?? 'Deployment', path: pathSegments.slice(0, 2).join('/') },
					...pathSegments
						.slice(2)
						.map((label, index) => ({ label, path: pathSegments.slice(0, index + 3).join('/') }))
				]
			: pathSegments.map((label, index) => ({
					label,
					path: pathSegments.slice(0, index + 1).join('/')
				}));
	});
	let foldMenu = $state<{ x: number; y: number } | null>(null);
	let barWidth = $state(0);
	// A phone's bar has room for the drive and the open folder; the rest fold into the menu.
	const folded = $derived(foldCrumbs(breadcrumbs, barWidth > 0 && barWidth < 260 ? 2 : 4));
	let editing = $state(false);
	let pathBar = $state<HTMLDivElement>();

	/** Open the location editor; it focuses and selects the path itself. */
	export function edit(): void {
		editing = true;
	}

	function closeEditor(): void {
		editing = false;
		// Keep focus the user moved elsewhere; reclaim it only when the editor took it with it.
		void tick().then(() => {
			if (!document.activeElement || document.activeElement === document.body) pathBar?.focus();
		});
	}

	function activate(event: MouseEvent | KeyboardEvent): void {
		if (event.target instanceof Element && event.target.closest('button')) return;
		if (event instanceof KeyboardEvent) {
			if (event.key !== 'Enter' && event.key !== 'F2') return;
			event.preventDefault();
		}
		editing = true;
	}
</script>

<svelte:window
	onkeydown={(event) => {
		if (editing && event.key === 'Escape') {
			event.preventDefault();
			closeEditor();
		}
	}}
/>

{#if editing}
	{#await import('./PathEditor.svelte')}
		<div class="flex min-w-0 flex-1 items-center px-2 py-1 text-sm text-text-muted" role="status">
			Opening location editor…
		</div>
	{:then { default: PathEditor }}
		<PathEditor
			{serverName}
			{pathSegments}
			{roots}
			{onNavigate}
			{includeHiddenSuggestions}
			onClose={closeEditor}
		/>
	{:catch}
		<LoadError label="location editor" onClose={closeEditor} />
	{/await}
{:else}
	<div
		bind:this={pathBar}
		bind:clientWidth={barWidth}
		class="relative flex min-w-0 flex-1 cursor-text items-center gap-1.5 rounded border border-border-primary bg-surface-secondary px-2 py-1 focus-within:border-border-focus pointer-coarse:min-h-9"
		role="button"
		tabindex="0"
		aria-label="Edit location"
		onclick={activate}
		onkeydown={activate}
	>
		<button
			type="button"
			class="flex h-4.5 w-4.5 shrink-0 cursor-pointer items-center justify-center border-none bg-transparent text-text-secondary hover:text-text-primary"
			onclick={(event) => {
				event.stopPropagation();
				onNavigate?.('');
			}}
			ondragover={(event) => dropTarget?.over(event, '')}
			ondragleave={(event) => dropTarget?.leave(event)}
			title="Go to root"
		>
			<Home size={14} />
		</button>
		{#if pageTitle}
			<span class="min-w-0 truncate text-[13px] text-text-primary">{pageTitle}</span>
		{:else if pathSegments.length === 0}
			<span class="text-[13px] whitespace-nowrap text-text-primary">{rootLabel()}</span>
		{:else}
			<div class="flex min-w-0 flex-1 items-center gap-1 overflow-hidden whitespace-nowrap">
				{#each folded.shown as segment, index (segment.path)}
					{#if index > 0}<span class="text-xs text-text-muted">/</span>{/if}
					{#if index === 1 && folded.folded.length > 0}
						<!-- The middle of a long path, in a menu, as GTK's path bar folds it. -->
						<button
							type="button"
							class="cursor-pointer border-none bg-transparent p-0 text-[13px] text-text-secondary hover:text-white"
							title="More folders"
							aria-label="More folders"
							onclick={(event) => {
								event.stopPropagation();
								const bounds = event.currentTarget.getBoundingClientRect();
								foldMenu = { x: bounds.left, y: bounds.bottom + 4 };
							}}
						>
							…
						</button>
						<span class="text-xs text-text-muted">/</span>
					{/if}
					{#if index === folded.shown.length - 1}
						<span class="min-w-0 truncate text-[13px] text-text-primary">{segment.label}</span>
					{:else}
						<button
							type="button"
							class="cursor-pointer border-none bg-transparent p-0 text-[13px] text-text-secondary hover:text-white hover:underline"
							onclick={(event) => {
								event.stopPropagation();
								onNavigate?.(segment.path);
							}}
							onmousedown={(event) => {
								if (isMiddleButton(event)) event.preventDefault();
							}}
							onauxclick={(event) => {
								if (!isMiddleButton(event)) return;
								event.stopPropagation();
								openInNewTab(segment.path);
							}}
							class:ring-1={dropTarget?.overPath === segment.path}
							class:ring-accent={dropTarget?.overPath === segment.path}
							ondragover={(event) => {
								if (dropTarget?.over(event, segment.path)) event.stopPropagation();
							}}
							ondragleave={(event) => dropTarget?.leave(event)}
							ondrop={(event) => dropTarget?.drop(event, segment.path)}
							oncontextmenu={(event) => {
								event.preventDefault();
								event.stopPropagation();
								onPlaceMenu?.({ kind: 'folder', path: segment.path }, event.clientX, event.clientY);
							}}
						>
							{segment.label}
						</button>
					{/if}
				{/each}
			</div>
		{/if}
	</div>
{/if}

{#if foldMenu}
	{@const at = foldMenu}
	{#await import('./ui/ContextMenu.svelte') then { default: ContextMenu }}
		<ContextMenu
			items={folded.folded.map((segment) => ({ id: segment.path, label: segment.label }))}
			x={at.x}
			y={at.y}
			onSelect={(path) => onNavigate?.(path)}
			onClose={() => (foldMenu = null)}
		/>
	{/await}
{/if}
