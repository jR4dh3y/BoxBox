import { SvelteSet } from 'svelte/reactivity';
import type { FileInfo } from '#lib/api/files.js';
import {
	TypeAhead,
	cursorDelta,
	cursorMoveFor,
	cursorStep,
	moveCursor,
	type CursorLayout,
	toggleAt,
	typedCharacter,
	type Selection
} from './cursor.js';

export interface ViewCursorProps {
	items: readonly FileInfo[];
	selectedPaths: ReadonlySet<string>;
	onSelectionChange?: (paths: Set<string>) => void;
	/** Given, Space opens Quick Look on the cursor's item through its `preview` action; without it, Space selects. */
	onContextMenuAction?: (action: string, items: FileInfo[]) => void;
}

const IGNORED: KeyResult = { kind: 'ignored' };
const USED: KeyResult = { kind: 'used' };

/** How a click changed the selection; a plain click may also open the item. */
export type ClickResult = 'replaced' | 'changed';

/** What a key did: nothing of the cursor's, moved it to `index`, or was used without a move. */
export type KeyResult = { kind: 'ignored' } | { kind: 'moved'; index: number } | { kind: 'used' };

/**
 * The keyboard cursor and the selection gestures the list and the grid share: arrows, page
 * keys and type-ahead move the cursor, Space opens Quick Look when the view has it, clicks and
 * Ctrl+Space pick items, and Shift ranges start from the anchor the last plain pick left.
 */
export class ViewCursor {
	/** The item under the keyboard cursor. */
	activePath = $state<string | null>(null);
	// By path, so a sort or filter keeps it on its item, and an item gone from view drops it.
	private anchor: string | null = null;
	private readonly typing = new TypeAhead();
	private readonly props: () => ViewCursorProps;

	constructor(props: () => ViewCursorProps) {
		this.props = props;
	}

	/** A lone selected item takes the cursor and the anchor, as when Quick Look's arrows pick it. */
	follow(selected: ReadonlySet<string>): void {
		if (selected.size === 1) for (const path of selected) this.activePath = this.anchor = path;
	}

	get activeIndex(): number {
		const path = this.activePath;
		return path === null ? -1 : this.props().items.findIndex((item) => item.path === path);
	}

	private apply(next: Selection): void {
		this.anchor = this.paths()[next.anchor ?? -1] ?? null;
		// A move that keeps the selection publishes nothing, so `follow` leaves the cursor where it went.
		const props = this.props();
		if (next.paths !== props.selectedPaths) props.onSelectionChange?.(new SvelteSet(next.paths));
	}

	private selection(): Selection {
		// No path is empty, so a missing anchor finds nothing.
		const index = this.paths().indexOf(this.anchor ?? '');
		return { paths: this.props().selectedPaths, anchor: index < 0 ? null : index };
	}

	private paths(): string[] {
		return this.props().items.map((item) => item.path);
	}

	/** A click: plain replaces, Ctrl toggles, Shift selects a range, Ctrl+Shift adds one. */
	click(
		item: FileInfo,
		event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }
	): ClickResult {
		const paths = this.paths();
		const index = paths.indexOf(item.path);
		const active = this.activeIndex;
		this.activePath = item.path;
		if (index < 0) return 'changed';
		const command = event.ctrlKey || event.metaKey;
		if (event.shiftKey) {
			const range = moveCursor(
				paths,
				this.selection(),
				active < 0 ? null : active,
				index,
				'extend'
			);
			this.apply(
				command
					? {
							paths: new SvelteSet([...this.props().selectedPaths, ...range.paths]),
							anchor: range.anchor
						}
					: range
			);
			return 'changed';
		}
		if (command) {
			this.apply(toggleAt(paths, this.selection(), index));
			return 'changed';
		}
		this.apply(moveCursor(paths, this.selection(), null, index, 'select'));
		return 'replaced';
	}

	/** A checkbox or Space: picks or drops one item without touching the rest. */
	toggle(item: FileInfo): void {
		const index = this.paths().indexOf(item.path);
		this.activePath = item.path;
		if (index >= 0) this.apply(toggleAt(this.paths(), this.selection(), index));
	}

	/** Puts the cursor on `item`, as a right-click does, selecting it unless it already is. */
	point(item: FileInfo): void {
		this.activePath = item.path;
		if (!this.props().selectedPaths.has(item.path)) {
			const index = this.paths().indexOf(item.path);
			this.apply({ paths: new SvelteSet([item.path]), anchor: index < 0 ? null : index });
		}
	}

	/**
	 * Touch selection is on while a shown item is selected. A search can hide selected items, and
	 * those alone must not turn taps into picks, since the selection bars do not count them.
	 */
	get selecting(): boolean {
		const { items, selectedPaths } = this.props();
		return selectedPaths.size > 0 && items.some((item) => selectedPaths.has(item.path));
	}

	/**
	 * A tap on a touch screen, as phone file managers take it: it opens the item, or picks and
	 * unpicks it while something is selected. Returns whether to open it.
	 */
	tap(item: FileInfo): 'open' | 'picked' {
		if (!this.selecting) return 'open';
		this.toggle(item);
		return 'picked';
	}

	/** A long press: starts selecting with `item`, or adds it to what is selected. */
	hold(item: FileInfo): void {
		if (this.props().selectedPaths.has(item.path)) this.activePath = item.path;
		else this.toggle(item);
	}

	/** What a touch item menu acts on: the selection when it holds `item`, else `item` alone. */
	menuTargets(item: FileInfo): FileInfo[] {
		const { items, selectedPaths } = this.props();
		return selectedPaths.has(item.path) ? items.filter((i) => selectedPaths.has(i.path)) : [item];
	}

	/** Moves for a navigation, toggle or typed key. */
	key(
		event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>,
		layout: CursorLayout,
		now: number
	): KeyResult {
		const { items } = this.props();
		const paths = this.paths();
		const active = this.activeIndex < 0 ? null : this.activeIndex;
		if (event.altKey) return IGNORED;
		if (event.key === ' ' && !event.shiftKey) {
			if (active === null) return IGNORED;
			const { onContextMenuAction } = this.props();
			if (onContextMenuAction && !event.ctrlKey && !event.metaKey) {
				onContextMenuAction('preview', [items[active]]);
				return USED;
			}
			this.apply(toggleAt(paths, this.selection(), active));
			return { kind: 'moved', index: active };
		}
		const delta = cursorDelta(event.key, layout);
		if (delta !== null) {
			const index = cursorStep(active, items.length, delta);
			if (index === null) return IGNORED;
			this.apply(moveCursor(paths, this.selection(), active, index, cursorMoveFor(event)));
			this.activePath = paths[index] ?? null;
			return { kind: 'moved', index };
		}
		const typed = typedCharacter(event);
		if (typed === null) return IGNORED;
		const index = this.typing.type(
			typed,
			now,
			items.map((item) => item.name),
			active
		);
		if (index === null) return USED;
		this.apply(moveCursor(paths, this.selection(), active, index, 'select'));
		this.activePath = paths[index] ?? null;
		return { kind: 'moved', index };
	}

	/** The selection when there is one, else the item under the cursor. */
	targets(): FileInfo[] {
		const { items, selectedPaths } = this.props();
		if (selectedPaths.size > 0) return items.filter((item) => selectedPaths.has(item.path));
		const active = items[this.activeIndex];
		return active ? [active] : [];
	}
}
