/**
 * The strip of the folder's items under Quick Look, laid out as the desktop app lays it: a dock
 * no wider than its room, centred on the current item once the folder does not fit.
 */

const TILE = 40;
const GAP = 8;
const STEP = TILE + GAP;
const DOCK_PAD = 6;
const DOCK_MAX = 760;
/** The strip's height, and the tray's inside the dock's padding. */
export const STRIP_HEIGHT = 60;
const INNER = STRIP_HEIGHT - DOCK_PAD * 2;

export interface StripTile {
	index: number;
	left: number;
	top: number;
	size: number;
	opacity: number;
	selected: boolean;
}

export interface StripLayout {
	dock: number;
	tiles: StripTile[];
}

/** The dock and its tiles for `count` items with `current` shown, in `width`; null for one item. */
export function stripLayout(count: number, current: number, width: number): StripLayout | null {
	if (count < 2) return null;
	const dock = Math.min(count * STEP - GAP + DOCK_PAD * 2, Math.min(width, DOCK_MAX));
	const inner = dock - DOCK_PAD * 2;
	const half = inner / 2;
	// When the whole folder fits it is laid out from the left, every tile in place.
	const fits = count * STEP - GAP <= inner + 0.5;
	const reach = Math.ceil(half / STEP) + 1;
	const first = fits ? 0 : Math.max(0, Math.floor(current - reach));
	const last = fits ? count - 1 : Math.min(count - 1, Math.ceil(current + reach));
	const tiles: StripTile[] = [];
	for (let index = first; index <= last; index++) {
		const selected = index === current;
		const offset = (index - current) * STEP;
		const x = fits ? index * STEP : half + offset - TILE / 2;
		// When the folder does not fit, the far tiles fade out at the dock's ends.
		const edge = fits
			? 0
			: Math.min(1, Math.max(0, (Math.abs(offset) - (half - STEP * 1.5)) / STEP));
		const size = selected ? TILE + 6 : TILE;
		tiles.push({
			index,
			left: x - (size - TILE) / 2,
			top: (INNER - size) / 2,
			size,
			opacity: (selected ? 1 : 0.6) * (1 - edge),
			selected
		});
	}
	return { dock, tiles };
}
