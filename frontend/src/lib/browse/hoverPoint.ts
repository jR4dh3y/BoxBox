/**
 * What rows, tiles and the sidebar report to the hover cards. The cards' own code loads on the
 * first rest (`hoverCards.svelte.ts`), so this stays small.
 */
import type { FileInfo } from '#lib/api/files.js';

export interface HoverPoint {
	x: number;
	y: number;
	touch: boolean;
}

export function hoverPoint(event: PointerEvent): HoverPoint {
	return { x: event.clientX, y: event.clientY, touch: event.pointerType === 'touch' };
}

/** What a row or tile tells the card. */
export interface HoverTarget {
	rest(item: FileInfo, at: HoverPoint): void;
	hide(): void;
}

/**
 * A sidebar place or favorite, named but not placed by its row, or Recent, which is no folder.
 * Its card works out where it is (`sidebarPlace.ts`) once it shows.
 */
export type SidebarFolder =
	{ kind: 'place' | 'favorite'; path: string; name: string } | { kind: 'recent' };

/** The sidebar row the pointer is on. */
export type SidebarHover =
	| { kind: 'drive'; path: string; name: string; at: HoverPoint }
	| { kind: 'folder'; folder: SidebarFolder; at: HoverPoint };
