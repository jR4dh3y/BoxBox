<script lang="ts">
	/**
	 * The gallery's grid: square tiles under a heading per month, and the rail of years and
	 * months beside it. Only the rows on screen are drawn; the months tell the full height.
	 */
	import { onMount, untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import type { CatalogItem } from '#lib/api/catalogItem.js';
	import type { FileInfo } from '#lib/api/files.js';
	import { ViewCursor } from '#lib/browse/viewCursor.svelte.js';
	import { holdItems, touchScreen } from '#lib/browse/touch.svelte.js';
	import type { Gallery } from '#lib/library/gallery.svelte.js';
	import {
		HEADER,
		galleryLayout,
		itemPositions,
		neededCounts,
		monthAt,
		monthTitle,
		monthsBetween,
		railEntries,
		tilePosition,
		tilesBetween,
		verticalNeighbour,
		type GalleryLayout
	} from '#lib/library/months.js';
	import LoadError from '../LoadError.svelte';
	import RoundCheck from '../RoundCheck.svelte';
	import MediaTile from './MediaTile.svelte';

	let {
		gallery,
		selectedPaths,
		zoom,
		selectionCheckboxes,
		previewOnSingleClick,
		onSelectionChange,
		onOpen,
		onAction
	}: {
		gallery: Gallery;
		selectedPaths: ReadonlySet<string>;
		zoom: number;
		selectionCheckboxes: boolean;
		previewOnSingleClick: boolean;
		onSelectionChange: (paths: Set<string>) => void;
		onOpen: (item: FileInfo) => void;
		onAction: (action: string, items: FileInfo[]) => void;
	} = $props();

	/** Room around the tiles; less on a phone. */
	const pad = (width: number) => (width < 480 ? 8 : 12);
	/** An entry of the rail, as tall as its line. */
	const RAIL_ENTRY = 26;

	let viewport = $state<HTMLDivElement | null>(null);
	let width = $state(0);
	let height = $state(0);
	let scrollTop = $state(0);
	const inset = $derived(pad(width));
	const layout = $derived(galleryLayout(gallery.months, Math.max(0, width - inset * 2), zoom));
	const items = $derived(gallery.items);

	const positions = $derived(itemPositions(gallery.months, (month) => gallery.itemsOf(month)));

	const cursor = new ViewCursor(() => ({
		items,
		selectedPaths,
		onSelectionChange,
		onContextMenuAction: onAction
	}));
	$effect(() => cursor.follow(selectedPaths));

	// What the screen shows and half a screen more each way, which is drawn; a screen more
	// each way is read, so a scroll finds its tiles loaded.
	const drawnTop = $derived(scrollTop - height / 2);
	const drawnBottom = $derived(scrollTop + height * 1.5);
	const visible = $derived(monthsBetween(layout, drawnTop - HEADER, drawnBottom));
	$effect(() => {
		const needed = neededCounts(layout, scrollTop - height, scrollTop + height * 2);
		untrack(() => gallery.show(needed));
	});

	// A change of counts above the screen, or a new width, keeps what is on screen in place.
	let anchor: { month: string; offset: number; height: number } | null = null;
	function remember() {
		const block = monthAt(layout, scrollTop);
		anchor = block
			? { month: block.month, offset: scrollTop - block.top, height: block.height }
			: null;
		gallery.scrollTop = scrollTop;
	}
	let restored = false;
	$effect(() => {
		const current = layout;
		untrack(() => {
			if (!viewport || current.months.length === 0) return;
			if (!restored) {
				restored = true;
				viewport.scrollTop = gallery.scrollTop;
				scrollTop = viewport.scrollTop;
				remember();
				return;
			}
			if (!anchor) return;
			const block = current.months.find((month) => month.month === anchor?.month);
			if (!block) return;
			const target = block.top + (anchor.offset * block.height) / Math.max(1, anchor.height);
			if (Math.abs(target - viewport.scrollTop) > 0.5) {
				viewport.scrollTop = target;
				scrollTop = viewport.scrollTop;
			}
			remember();
		});
	});

	let frame = 0;
	function handleScroll() {
		if (frame) return;
		frame = requestAnimationFrame(() => {
			frame = 0;
			if (!viewport) return;
			scrollTop = viewport.scrollTop;
			remember();
		});
	}

	onMount(() => {
		if (!viewport) return;
		const node = viewport;
		const observer = new ResizeObserver(() => {
			width = node.clientWidth;
			height = node.clientHeight;
		});
		observer.observe(node);
		width = node.clientWidth;
		height = node.clientHeight;
		return () => {
			observer.disconnect();
			cancelAnimationFrame(frame);
		};
	});

	/** Scrolls so `item` is in view, as Quick Look's arrows and the keyboard move to it. */
	function reveal(path: string) {
		const at = positions.get(path);
		const block = at && layout.months[at.month];
		if (!at || !block || !viewport) return;
		const { top } = tilePosition(layout, block, at.index);
		if (top < scrollTop + HEADER) viewport.scrollTop = top - HEADER;
		else if (top + layout.tile > scrollTop + height)
			viewport.scrollTop = top + layout.tile - height;
	}
	$effect(() => {
		if (selectedPaths.size !== 1) return;
		const [path] = selectedPaths;
		untrack(() => reveal(path));
	});

	function jump(month: string) {
		const block = layout.months.find((entry) => entry.month === month);
		if (block && viewport) viewport.scrollTop = block.top;
	}

	const rail = $derived(
		railEntries(
			layout.months.map((block) => block.month),
			Math.floor((height - 24) / RAIL_ENTRY)
		)
	);
	const shownMonth = $derived(monthAt(layout, scrollTop + 1)?.month ?? null);
	function railAt(event: PointerEvent) {
		const target = document.elementFromPoint(event.clientX, event.clientY);
		const month = target instanceof HTMLElement ? target.dataset.month : undefined;
		if (month) jump(month);
	}

	let contextMenu = $state<{
		x: number;
		y: number;
		items: FileInfo[];
		selectable?: boolean;
	} | null>(null);
	const touch = $derived(touchScreen.current);
	const selecting = $derived(touch && cursor.selecting);
	const showCheckboxes = $derived(selectionCheckboxes && !touch);
	const shownActive = $derived(touch ? null : cursor.activePath);

	function handleClick(item: CatalogItem, event: MouseEvent) {
		viewport?.focus({ preventScroll: true });
		if (touchScreen.finger) {
			if (cursor.tap(item) === 'open') onOpen(item);
			return;
		}
		if (cursor.click(item, event) === 'replaced' && previewOnSingleClick) onOpen(item);
	}

	function handleDoubleClick(item: CatalogItem) {
		if (touchScreen.finger || previewOnSingleClick) return;
		onOpen(item);
	}

	function openMenu(item: CatalogItem, x: number, y: number) {
		viewport?.focus({ preventScroll: true });
		if (touchScreen.finger) {
			contextMenu = { x, y, items: cursor.menuTargets(item), selectable: !selecting };
			return;
		}
		cursor.point(item);
		const picked = items.filter(
			(entry) => selectedPaths.has(entry.path) || entry.path === item.path
		);
		contextMenu = { x, y, items: picked.length > 0 ? picked : [item] };
	}

	function handleKeyDown(event: KeyboardEvent) {
		if (event.target instanceof Element && event.target.closest('[role="menu"]')) return;
		if (event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey)) {
			event.preventDefault();
			const targets = cursor.targets();
			const bounds = viewport?.getBoundingClientRect();
			if (targets.length > 0 && bounds)
				contextMenu = { x: bounds.left + 40, y: bounds.top + 40, items: targets };
			return;
		}
		if (items.length === 0) return;
		const page = Math.max(1, Math.floor(height / (layout.tile + 2))) * layout.columns;
		// Up and down follow the rows as drawn, across the month headings.
		if ((event.key === 'ArrowUp' || event.key === 'ArrowDown') && !event.altKey) {
			const active = cursor.activePath ? positions.get(cursor.activePath) : undefined;
			if (active) {
				event.preventDefault();
				const next = verticalNeighbour(
					layout,
					active.month,
					active.index,
					event.key === 'ArrowDown' ? 1 : -1
				);
				const target = next && gallery.itemsOf(layout.months[next.month]?.month ?? '')[next.index];
				const to = target ? positions.get(target.path) : undefined;
				if (!to) return;
				// A step of the distance between them, as an arrow key in a grid takes it.
				const step = {
					key: 'ArrowDown',
					shiftKey: event.shiftKey,
					ctrlKey: event.ctrlKey,
					metaKey: event.metaKey,
					altKey: false
				};
				const moved = cursor.key(
					step,
					{ grid: true, columns: to.flat - active.flat, page },
					performance.now()
				);
				if (moved.kind === 'moved') reveal(items[moved.index]?.path ?? '');
				return;
			}
		}
		const moved = cursor.key(
			event,
			{ grid: true, columns: layout.columns, page },
			performance.now()
		);
		if (moved.kind !== 'ignored') {
			event.preventDefault();
			if (moved.kind === 'moved') reveal(items[moved.index]?.path ?? '');
			return;
		}
		const active = items[cursor.activeIndex];
		if (event.key === 'Enter' && !event.altKey && active) {
			event.preventDefault();
			onOpen(active);
			return;
		}
		// The gallery is no folder, so of the file keys only Copy applies.
		const copy = (event.key === 'c' || event.key === 'C') && (event.ctrlKey || event.metaKey);
		const targets = cursor.targets();
		if (!copy || targets.length === 0) return;
		event.preventDefault();
		onAction('copy', targets);
	}

	function handleMenuSelect(action: string) {
		if (contextMenu && action === 'select')
			onSelectionChange(new SvelteSet(contextMenu.items.map((entry) => entry.path)));
		else if (contextMenu) onAction(action, contextMenu.items);
		contextMenu = null;
		viewport?.focus({ preventScroll: true });
	}

	function tiles(current: GalleryLayout) {
		return visible.flatMap((block) => {
			const range = tilesBetween(current, block, drawnTop, drawnBottom);
			const loaded = gallery.itemsOf(block.month);
			return Array.from({ length: Math.max(0, range.to - range.from) }, (_, offset) => {
				const index = range.from + offset;
				return { block, index, item: loaded[index], at: tilePosition(current, block, index) };
			});
		});
	}
	const drawn = $derived(tiles(layout));
</script>

<div class="flex min-h-0 flex-1">
	<div
		bind:this={viewport}
		class="file-surface relative min-h-0 min-w-0 flex-1 overflow-y-auto outline-none [overflow-anchor:none]"
		role="listbox"
		tabindex="0"
		aria-label="Gallery"
		aria-multiselectable="true"
		onscroll={handleScroll}
		onkeydown={handleKeyDown}
		onfocus={() => {
			if (cursor.activePath === null && drawn[0]?.item) cursor.activePath = drawn[0].item.path;
		}}
		{@attach holdItems((path) => {
			const held = items.find((item) => item.path === path);
			if (held) cursor.hold(held);
		})}
	>
		<div class="relative" style:height="{layout.height + inset}px" style:margin="0 {inset}px">
			{#each visible as block (block.month)}
				<div
					class="absolute right-0 left-0 flex items-end justify-between pb-1.5 text-[13px] font-semibold text-text-primary"
					style:top="{block.top}px"
					style:height="{HEADER}px"
				>
					<span>{monthTitle(block.month)}</span>
					<span class="text-xs font-normal text-text-muted">
						{block.count.toLocaleString('en-US')}
					</span>
				</div>
			{/each}
			{#each drawn as tile (tile.item?.path ?? `${tile.block.month}:${tile.index}`)}
				{@const item = tile.item}
				{#if item}
					{@const selected = selectedPaths.has(item.path)}
					<!-- A div, because the selection checkbox cannot sit inside a button. The grid owns the keys. -->
					<!-- svelte-ignore a11y_click_events_have_key_events -->
					<div
						class="group/tile absolute cursor-default overflow-hidden rounded-[2px] bg-surface-secondary select-none pointer-coarse:[-webkit-touch-callout:none]"
						style:top="{tile.at.top}px"
						style:left="{tile.at.left}px"
						style:width="{layout.tile}px"
						style:height="{layout.tile}px"
						role="option"
						tabindex="-1"
						aria-selected={selected}
						aria-label={item.name}
						title={item.name}
						data-file-path={item.path}
						onpointerdown={(event) => {
							if (event.pointerType !== 'touch') cursor.activePath = item.path;
						}}
						onclick={(event) => handleClick(item, event)}
						ondblclick={() => handleDoubleClick(item)}
						oncontextmenu={(event) => {
							event.preventDefault();
							openMenu(item, event.clientX, event.clientY);
						}}
					>
						<MediaTile {item} {selected} active={shownActive === item.path} size={layout.tile} />
						{#if selecting}
							<span class="absolute top-1.5 left-1.5">
								<RoundCheck checked={selected} size={20} />
							</span>
						{:else if showCheckboxes}
							<input
								type="checkbox"
								tabindex="-1"
								checked={selected}
								aria-label={`Select ${item.name}`}
								class="absolute top-1.5 left-1.5 m-0 cursor-pointer accent-accent {selected
									? ''
									: 'opacity-0 group-hover/tile:opacity-100'}"
								onclick={(event) => event.stopPropagation()}
								ondblclick={(event) => event.stopPropagation()}
								onchange={() => cursor.toggle(item)}
							/>
						{/if}
					</div>
				{:else}
					<div
						class="absolute rounded-[2px] bg-surface-secondary"
						style:top="{tile.at.top}px"
						style:left="{tile.at.left}px"
						style:width="{layout.tile}px"
						style:height="{layout.tile}px"
						aria-hidden="true"
					></div>
				{/if}
			{/each}
		</div>
	</div>
	{#if rail.length > 1}
		<nav
			class="flex w-10 shrink-0 touch-none flex-col items-end justify-start gap-0 overflow-hidden py-3 pr-2 text-[11px] text-text-muted select-none"
			aria-label="Jump to a date"
			onpointerdown={(event) => {
				event.currentTarget.setPointerCapture(event.pointerId);
				railAt(event);
			}}
			onpointermove={(event) => {
				if (event.buttons) railAt(event);
			}}
		>
			{#each rail as entry (entry.month)}
				<button
					type="button"
					class="flex h-[26px] shrink-0 cursor-pointer items-center hover:text-text-primary {shownMonth &&
					entry.months.includes(shownMonth)
						? 'font-medium text-text-primary'
						: ''}"
					data-month={entry.month}
					onclick={() => jump(entry.month)}
				>
					{entry.label}
				</button>
			{/each}
		</nav>
	{/if}
</div>

{#if contextMenu}
	{#await import('../FileContextMenu.svelte') then { default: FileContextMenu }}
		<FileContextMenu
			items={contextMenu.items}
			canPaste={false}
			favoritePaths={new Set()}
			readOnly
			listing="gallery"
			selectable={contextMenu.selectable}
			x={contextMenu.x}
			y={contextMenu.y}
			onSelect={handleMenuSelect}
			onClose={() => {
				contextMenu = null;
				viewport?.focus({ preventScroll: true });
			}}
		/>
	{:catch}
		<LoadError label="item menu" onClose={() => (contextMenu = null)} />
	{/await}
{/if}
