/**
 * The card a row or tile shows when the pointer rests on it, as the desktop app and File Pilot
 * show it: what the item is, how big it is, and what a folder holds, without selecting it.
 */
import type { DriveStats, FileInfo, MountPoint } from '#lib/api/files.js';
import type { Cards, HoverCardsOptions } from './hoverCards.svelte.js';
import type { HoverPoint, HoverTarget, SidebarFolder } from './hoverPoint.js';
import { browseRequests } from './requests.svelte.js';
import { placeCard, type PlaceCard } from './sidebarPlace.js';

/** The desktop app's: GPUI's 500 ms tooltip delay and 250 ms more, so a pass across the grid shows nothing. */
export const HOVER_CARD_DELAY_MS = 750;

export interface FolderTotals {
	files: number;
	folders: number;
	bytes: number;
}

export type HoverContents =
	{ kind: 'loading' } | { kind: 'ready'; totals: FolderTotals } | { kind: 'failed' };

export type HoverCardState =
	| { kind: 'hidden' }
	| { kind: 'waiting'; item: FileInfo }
	| {
			kind: 'shown';
			item: FileInfo;
			x: number;
			y: number;
			/** Set for search results, which come from many folders. */
			location: string | null;
			/** Null for a file. */
			contents: HoverContents | null;
	  };

/** A server folder's own listing, one level down, as the desktop app counts a server's folder. */
export function folderTotals(items: readonly FileInfo[]): FolderTotals {
	let files = 0;
	let folders = 0;
	let bytes = 0;
	for (const item of items) {
		if (item.isDir) folders++;
		else {
			files++;
			bytes += item.size;
		}
	}
	return { files, folders, bytes };
}

export function describeTotals({ files, folders }: FolderTotals): string {
	const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
	const parts = folders > 0 ? [count(folders, 'folder', 'folders')] : [];
	parts.push(count(files, 'file', 'files'));
	return parts.join(', ');
}

/** Where a card of `width` and `height` sits: below and right of the pointer, inside the window. */
export function cardPlacement(
	at: { x: number; y: number },
	width: number,
	height: number,
	viewport: { width: number; height: number }
): { left: number; top: number } {
	const left = Math.max(8, Math.min(at.x + 12, viewport.width - width - 8));
	const below = at.y + 20;
	const top = below + height > viewport.height - 8 ? Math.max(8, at.y - height - 8) : below;
	return { left, top };
}

export interface HoverCardOptions {
	/** Whether Settings show the card. */
	enabled: () => boolean;
	/** Where a search result lives, or null outside search. */
	location: (item: FileInfo) => string | null;
	/** A folder's listing; it may come from the cache the hover prefetch filled. */
	listFolder: (path: string) => Promise<readonly FileInfo[]>;
	delayMs?: number;
}

export class HoverCard implements HoverTarget {
	state = $state.raw<HoverCardState>({ kind: 'hidden' });
	private timer: ReturnType<typeof setTimeout> | undefined;
	private pointer = { x: 0, y: 0 };
	private generation = 0;
	private readonly options: HoverCardOptions;

	constructor(options: HoverCardOptions) {
		this.options = options;
	}

	/** The pointer reached an item, or moved over it; the card waits for it to rest. */
	rest(item: FileInfo, at: HoverPoint): void {
		if (!this.options.enabled() || at.touch) return;
		this.pointer = { x: at.x, y: at.y };
		const current = this.state;
		if (current.kind !== 'hidden' && current.item.path === item.path) {
			// Moving inside the item restarts the wait until the card is up.
			if (current.kind === 'waiting') this.wait(item);
			return;
		}
		this.wait(item);
	}

	/** The pointer left the item, pressed, or a menu, drag or dialog covered it. */
	hide(): void {
		clearTimeout(this.timer);
		this.generation++;
		if (this.state.kind !== 'hidden') this.state = { kind: 'hidden' };
	}

	private wait(item: FileInfo): void {
		clearTimeout(this.timer);
		const generation = ++this.generation;
		this.state = { kind: 'waiting', item };
		this.timer = setTimeout(
			() => this.show(item, generation),
			this.options.delayMs ?? HOVER_CARD_DELAY_MS
		);
	}

	private show(item: FileInfo, generation: number): void {
		if (generation !== this.generation) return;
		this.state = {
			kind: 'shown',
			item,
			x: this.pointer.x,
			y: this.pointer.y,
			location: this.options.location(item),
			contents: item.isDir ? { kind: 'loading' } : null
		};
		if (!item.isDir) return;
		void this.options.listFolder(item.path).then(
			(items) => this.settle(generation, { kind: 'ready', totals: folderTotals(items) }),
			() => this.settle(generation, { kind: 'failed' })
		);
	}

	private settle(generation: number, contents: HoverContents): void {
		const current = this.state;
		if (generation === this.generation && current.kind === 'shown')
			this.state = { ...current, contents };
	}
}

/*
 * A sidebar drive's card, as the desktop app's `DriveHover`: what the drive is, how full, and
 * where it lives, without opening the drives page.
 */

export type DriveUsage =
	{ kind: 'loading' } | { kind: 'ready'; drive: DriveStats } | { kind: 'failed' };

export type DriveHoverState =
	| { kind: 'hidden' }
	| { kind: 'waiting'; path: string }
	| { kind: 'shown'; path: string; name: string; x: number; y: number; usage: DriveUsage };

export interface DriveHoverOptions {
	/** Whether Settings show hover cards. */
	enabled: () => boolean;
	/** Every drive's stats; the drives page may have loaded them already. */
	stats: () => Promise<readonly DriveStats[]>;
	delayMs?: number;
}

export class DriveHover {
	state = $state.raw<DriveHoverState>({ kind: 'hidden' });
	private timer: ReturnType<typeof setTimeout> | undefined;
	private pointer = { x: 0, y: 0 };
	private generation = 0;
	private readonly options: DriveHoverOptions;

	constructor(options: DriveHoverOptions) {
		this.options = options;
	}

	/** The pointer reached a drive's row, or moved over it; the card waits for it to rest. */
	rest(path: string, name: string, at: HoverPoint): void {
		if (!this.options.enabled() || at.touch) return;
		this.pointer = { x: at.x, y: at.y };
		const current = this.state;
		if (current.kind === 'shown' && current.path === path) return;
		clearTimeout(this.timer);
		const generation = ++this.generation;
		this.state = { kind: 'waiting', path };
		this.timer = setTimeout(
			() => this.show(path, name, generation),
			this.options.delayMs ?? HOVER_CARD_DELAY_MS
		);
	}

	hide(): void {
		clearTimeout(this.timer);
		this.generation++;
		if (this.state.kind !== 'hidden') this.state = { kind: 'hidden' };
	}

	private show(path: string, name: string, generation: number): void {
		if (generation !== this.generation) return;
		this.state = { kind: 'shown', path, name, ...this.pointer, usage: { kind: 'loading' } };
		void this.options.stats().then(
			(drives) => {
				const drive = drives.find((candidate) => candidate.name === path);
				this.settle(generation, drive ? { kind: 'ready', drive } : { kind: 'failed' });
			},
			() => this.settle(generation, { kind: 'failed' })
		);
	}

	private settle(generation: number, usage: DriveUsage): void {
		const current = this.state;
		if (generation === this.generation && current.kind === 'shown')
			this.state = { ...current, usage };
	}
}

/*
 * A sidebar place's or favorite's card, as the desktop app's `PlaceHover`: where the folder is
 * and what it holds, since the row shows only its name. No date: a folder's own changes only
 * when an entry directly in it comes or goes, which says little about what it holds.
 */

export type PlaceFacts =
	{ kind: 'loading' } | { kind: 'ready'; totals: FolderTotals } | { kind: 'failed' };

export type PlaceHoverState =
	| { kind: 'hidden' }
	| { kind: 'waiting'; key: string }
	| { kind: 'shown'; key: string; card: PlaceCard; x: number; y: number; facts: PlaceFacts };

export interface PlaceHoverOptions {
	/** Whether Settings show hover cards. */
	enabled: () => boolean;
	/** The drives and places, which say where a folder is. */
	roots: () => readonly MountPoint[];
	listFolder: (path: string) => Promise<readonly FileInfo[]>;
	/** What Recent lists; the Recent page may have loaded it already. */
	recent: () => Promise<readonly FileInfo[]>;
	delayMs?: number;
}

function folderKey(folder: SidebarFolder): string {
	return folder.kind === 'recent' ? 'recent' : folder.path;
}

export class PlaceHover {
	state = $state.raw<PlaceHoverState>({ kind: 'hidden' });
	private timer: ReturnType<typeof setTimeout> | undefined;
	private pointer = { x: 0, y: 0 };
	private generation = 0;
	private readonly options: PlaceHoverOptions;

	constructor(options: PlaceHoverOptions) {
		this.options = options;
	}

	/** The pointer reached a place's row, or moved over it; the card waits for it to rest. */
	rest(folder: SidebarFolder, at: HoverPoint): void {
		if (!this.options.enabled() || at.touch) return;
		this.pointer = { x: at.x, y: at.y };
		const key = folderKey(folder);
		const current = this.state;
		if (current.kind === 'shown' && current.key === key) return;
		clearTimeout(this.timer);
		const generation = ++this.generation;
		this.state = { kind: 'waiting', key };
		this.timer = setTimeout(
			() => this.show(folder, generation),
			this.options.delayMs ?? HOVER_CARD_DELAY_MS
		);
	}

	hide(): void {
		clearTimeout(this.timer);
		this.generation++;
		if (this.state.kind !== 'hidden') this.state = { kind: 'hidden' };
	}

	private show(folder: SidebarFolder, generation: number): void {
		if (generation !== this.generation) return;
		const card = placeCard(this.options.roots(), folder);
		this.state = {
			kind: 'shown',
			key: folderKey(folder),
			card,
			...this.pointer,
			facts: { kind: 'loading' }
		};
		void this.read(folder).then(
			(ready) => this.settle(generation, ready),
			() => this.settle(generation, { kind: 'failed' })
		);
	}

	private async read(folder: SidebarFolder): Promise<PlaceFacts> {
		const items = await (folder.kind === 'recent'
			? this.options.recent()
			: this.options.listFolder(folder.path));
		return { kind: 'ready', totals: folderTotals(items) };
	}

	private settle(generation: number, facts: PlaceFacts): void {
		const current = this.state;
		if (generation === this.generation && current.kind === 'shown')
			this.state = { ...current, facts };
	}
}

/** Recent's files, which the Recent page may have loaded already. */
async function recentFiles(): Promise<readonly FileInfo[]> {
	const { recent } = browseRequests.catalog();
	await recent.load();
	if (recent.error) throw recent.error;
	return recent.value ?? [];
}

/** A view's cards. Each shows alone: resting on one thing hides the card of another. */
export function createCards(options: HoverCardsOptions): Cards {
	const file = new HoverCard(options);
	const drive = new DriveHover(options);
	const place = new PlaceHover({ recent: recentFiles, ...options });
	return {
		file,
		drive,
		place,
		get shown() {
			return [file, drive, place].some((card) => card.state.kind === 'shown');
		},
		show(resting) {
			if (resting.kind !== 'file') file.hide();
			if (resting.kind !== 'drive') drive.hide();
			if (resting.kind !== 'folder') place.hide();
			if (resting.kind === 'file') file.rest(resting.item, resting.at);
			else if (resting.kind === 'drive') drive.rest(resting.path, resting.name, resting.at);
			else place.rest(resting.folder, resting.at);
		},
		hide() {
			file.hide();
			drive.hide();
			place.hide();
		}
	};
}
