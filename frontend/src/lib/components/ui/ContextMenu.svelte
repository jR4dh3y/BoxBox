<script lang="ts">
	/**
	 * Context Menu component - reusable right-click menu
	 * Follows UI component patterns from contributing guidelines
	 */
	import { tick } from 'svelte';
	import { ChevronRight } from 'lucide-svelte';
	import { createHoverIntent } from '#lib/utils/hoverIntent.js';
	import { menuKeyTarget } from '#lib/utils/menuKeys.js';

	export interface ContextMenuItem {
		id: string;
		label: string;
		icon?: typeof import('lucide-svelte').Copy;
		disabled?: boolean;
		separator?: boolean;
		shortcut?: string;
		/** Items shown beside this one while it is pointed at or chosen; it has no action itself. */
		submenu?: ContextMenuItem[];
	}

	interface Props {
		items: ContextMenuItem[];
		aboveSidebar?: boolean;
		x: number;
		y: number;
		onSelect: (id: string) => void;
		onClose: () => void;
	}

	let { items, x, y, onSelect, onClose, aboveSidebar = false }: Props = $props();

	let menuWidth = $state(0);
	let menuHeight = $state(0);
	let viewportWidth = $state(0);
	let viewportHeight = $state(0);
	let adjustedX = $derived(Math.max(8, Math.min(x, viewportWidth - menuWidth - 8)));
	let adjustedY = $derived(Math.max(8, Math.min(y, viewportHeight - menuHeight - 8)));

	/** The open submenu, beside the row that opened it, which takes focus back when it closes. */
	let submenu = $state<{ id: string; parent: HTMLElement; row: DOMRect } | null>(null);
	let submenuElement = $state<HTMLElement>();
	let submenuWidth = $state(0);
	let submenuHeight = $state(0);
	const submenuItems = $derived(items.find((item) => item.id === submenu?.id)?.submenu ?? []);
	// It opens to the right, or to the left when the right has no room.
	const submenuX = $derived.by(() => {
		if (!submenu) return 0;
		const right = submenu.row.right - 4;
		return right + submenuWidth + 8 <= viewportWidth
			? right
			: Math.max(8, submenu.row.left - submenuWidth + 4);
	});
	const submenuY = $derived(
		submenu ? Math.max(8, Math.min(submenu.row.top - 4, viewportHeight - submenuHeight - 8)) : 0
	);
	// A pointer on its way to a lower submenu item crosses the rows below its parent.
	const closeSoon = createHoverIntent(() => (submenu = null), 300);

	async function openSubmenu(item: ContextMenuItem, row: HTMLElement, focus = false) {
		if (item.disabled || !item.submenu?.length) return;
		closeSoon(null);
		if (submenu?.id !== item.id)
			submenu = { id: item.id, parent: row, row: row.getBoundingClientRect() };
		if (!focus) return;
		await tick();
		submenuElement?.querySelector<HTMLElement>('[role="menuitem"]:not(:disabled)')?.focus();
	}

	function closeSubmenu() {
		closeSoon(null);
		submenu?.parent.focus();
		submenu = null;
	}

	// The submenu is placed beside its row when it opens, so a scroll of the main menu closes it.
	function closeSubmenuOnScroll() {
		if (!submenu) return;
		closeSoon(null);
		if (submenuElement?.contains(document.activeElement))
			submenu.parent.focus({ preventScroll: true });
		submenu = null;
	}

	function handleItemClick(item: ContextMenuItem, row: HTMLElement) {
		if (item.disabled || item.separator) return;
		if (item.submenu) {
			void openSubmenu(item, row);
			return;
		}
		onSelect(item.id);
		onClose();
	}

	function handleRowKey(event: KeyboardEvent, item: ContextMenuItem, nested: boolean) {
		const row = event.currentTarget;
		if (!(row instanceof HTMLElement)) return;
		if (!nested && item.submenu && ['ArrowRight', 'Enter', ' '].includes(event.key)) {
			event.preventDefault();
			void openSubmenu(item, row, true);
		} else if (nested && ['ArrowLeft', 'Escape', 'Tab'].includes(event.key)) {
			// Back to its parent row, so Escape closes one level and Tab continues the main menu.
			event.preventDefault();
			event.stopPropagation();
			closeSubmenu();
		} else if (nested) {
			const rows = [
				...(submenuElement?.querySelectorAll<HTMLElement>('[role="menuitem"]:not(:disabled)') ?? [])
			];
			const target = menuKeyTarget(event.key, rows.indexOf(row), rows.length);
			if (target === null) return;
			event.preventDefault();
			rows[target]?.focus();
		}
	}

	function handleKeyDown(event: KeyboardEvent) {
		if (event.key === 'Escape') {
			onClose();
		}
	}

	function handleBackdropClick(event: MouseEvent) {
		if (event.target === event.currentTarget) {
			onClose();
		}
	}
</script>

<svelte:window
	bind:innerWidth={viewportWidth}
	bind:innerHeight={viewportHeight}
	onkeydown={handleKeyDown}
/>

{#snippet rows(list: ContextMenuItem[], nested: boolean)}
	{#each list as item (item.id)}
		{#if item.separator}
			<div class="mx-2 my-1 h-px bg-border-secondary"></div>
		{:else}
			<button
				type="button"
				class="flex w-full items-center gap-3 px-3 py-2 text-left text-[13px] transition-colors pointer-coarse:py-2.5
						{item.disabled
					? 'cursor-not-allowed text-text-disabled'
					: 'cursor-pointer text-text-primary hover:bg-surface-secondary'}
						{submenu?.id === item.id ? 'bg-surface-secondary' : ''}"
				disabled={item.disabled}
				onclick={(event) => handleItemClick(item, event.currentTarget)}
				onpointerenter={(event) => {
					if (nested || event.pointerType === 'touch') return;
					if (item.submenu) void openSubmenu(item, event.currentTarget);
					else if (submenu) closeSoon(item.id);
				}}
				onfocus={() => {
					// Tab onto another main row leaves the submenu behind.
					if (!nested && !item.submenu) submenu = null;
				}}
				onkeydown={(event) => handleRowKey(event, item, nested)}
				role="menuitem"
				aria-haspopup={item.submenu ? 'menu' : undefined}
				aria-expanded={item.submenu ? submenu?.id === item.id : undefined}
			>
				{#if item.icon}
					{@const IconComponent = item.icon}
					<span class="flex h-4 w-4 items-center justify-center text-text-secondary">
						<IconComponent size={14} />
					</span>
				{:else}
					<span class="w-4"></span>
				{/if}
				<span class="flex-1">{item.label}</span>
				{#if item.shortcut}
					<span class="text-[11px] text-text-muted pointer-coarse:hidden">{item.shortcut}</span>
				{/if}
				{#if item.submenu}
					<ChevronRight size={14} class="text-text-secondary" />
				{/if}
			</button>
		{/if}
	{/each}
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<!-- A menu inside a list or grid keeps its keys from the view's own handler; Escape still reaches the window to close it. -->
<div
	class={['fixed inset-0', aboveSidebar ? 'z-[65]' : 'z-50']}
	onclick={handleBackdropClick}
	onkeydown={(e) => e.key !== 'Escape' && e.stopPropagation()}
	oncontextmenu={(e) => {
		e.preventDefault();
		onClose();
	}}
>
	<div
		bind:offsetWidth={menuWidth}
		bind:offsetHeight={menuHeight}
		class="fixed max-h-[calc(100dvh-16px)] w-max max-w-[min(17.5rem,calc(100dvw-16px))] origin-top-left overflow-y-auto overscroll-contain rounded-lg border border-border-primary bg-surface-context-menu py-1 shadow-xl motion-safe:animate-pop-in sm:min-w-45"
		style:left={`${adjustedX}px`}
		style:top={`${adjustedY}px`}
		onscroll={closeSubmenuOnScroll}
		role="menu"
	>
		{@render rows(items, false)}
	</div>
	{#if submenu && submenuItems.length > 0}
		<div
			bind:this={submenuElement}
			bind:offsetWidth={submenuWidth}
			bind:offsetHeight={submenuHeight}
			onpointerenter={() => closeSoon(null)}
			tabindex="-1"
			class="fixed max-h-[calc(100dvh-16px)] w-max max-w-[min(17.5rem,calc(100dvw-16px))] overflow-y-auto overscroll-contain rounded-lg border border-border-primary bg-surface-context-menu py-1 shadow-xl sm:min-w-45"
			style:left={`${submenuX}px`}
			style:top={`${submenuY}px`}
			role="menu"
		>
			{@render rows(submenuItems, true)}
		</div>
	{/if}
</div>
