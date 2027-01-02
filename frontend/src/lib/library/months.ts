/**
 * The gallery's layout: square tiles under a heading per month, measured from the month counts
 * alone, so the grid has its full height before any month's items load.
 */
import type { MonthCount } from '#lib/api/library.js';

/** The smallest tile at each grid zoom step; tiles grow to fill the row. */
const TILE_STEPS = [88, 120, 152, 200, 256] as const;
/** A phone's tiles at the default step: three across at 360 pixels. */
const NARROW_TILE = 96;
const NARROW_WIDTH = 480;

export const GAP = 2;
export const HEADER = 36;
/** Below a month's last row. */
export const MONTH_END = 8;

export interface MonthBlock {
	month: string;
	count: number;
	top: number;
	rows: number;
	height: number;
}

export interface GalleryLayout {
	columns: number;
	tile: number;
	months: MonthBlock[];
	height: number;
}

export function tileTarget(zoom: number, width: number): number {
	const step = Math.min(TILE_STEPS.length - 1, Math.max(0, Math.trunc(zoom)));
	const target = TILE_STEPS[step] ?? TILE_STEPS[1];
	return width < NARROW_WIDTH && step === 1 ? NARROW_TILE : target;
}

export function galleryLayout(
	months: readonly MonthCount[],
	width: number,
	zoom: number
): GalleryLayout {
	const target = tileTarget(zoom, width);
	const columns = Math.max(2, Math.floor((width + GAP) / (target + GAP)));
	const tile = Math.max(1, (width - (columns - 1) * GAP) / columns);
	let top = 0;
	const blocks = months.map(({ month, count }) => {
		const rows = Math.ceil(count / columns);
		const height = HEADER + rows * tile + Math.max(0, rows - 1) * GAP + MONTH_END;
		const block = { month, count, top, rows, height };
		top += height;
		return block;
	});
	return { columns, tile, months: blocks, height: top };
}

/** Where a month's `index`th tile sits, from the top of the grid. */
export function tilePosition(layout: GalleryLayout, block: MonthBlock, index: number) {
	const row = Math.floor(index / layout.columns);
	const column = index % layout.columns;
	return {
		top: block.top + HEADER + row * (layout.tile + GAP),
		left: column * (layout.tile + GAP),
		row,
		column
	};
}

/** The months that reach into `[top, bottom)`. */
export function monthsBetween(layout: GalleryLayout, top: number, bottom: number): MonthBlock[] {
	return layout.months.filter((block) => block.top < bottom && block.top + block.height > top);
}

/** For each month reaching into `[top, bottom)`, how many of its items that shows. */
export function neededCounts(
	layout: GalleryLayout,
	top: number,
	bottom: number
): Map<string, number> {
	const needed = new Map<string, number>();
	for (const block of monthsBetween(layout, top, bottom))
		needed.set(block.month, Math.max(1, tilesBetween(layout, block, top, bottom).to));
	return needed;
}

export interface ItemPosition {
	/** The month's place in the layout. */
	month: number;
	/** The item's place in its month. */
	index: number;
	/** Its place among every item read so far. */
	flat: number;
}

/** Where each item read so far sits, by path. */
export function itemPositions(
	months: readonly { month: string }[],
	itemsOf: (month: string) => readonly { path: string }[]
): Map<string, ItemPosition> {
	const found = new Map<string, ItemPosition>();
	let flat = 0;
	months.forEach(({ month }, monthIndex) => {
		itemsOf(month).forEach((item, index) => {
			found.set(item.path, { month: monthIndex, index, flat: flat++ });
		});
	});
	return found;
}

/** The month at `offset`, or the last one past the end. */
export function monthAt(layout: GalleryLayout, offset: number): MonthBlock | undefined {
	return layout.months.find((block) => offset < block.top + block.height) ?? layout.months.at(-1);
}

/** The tile indexes of `block` whose rows reach into `[top, bottom)`. */
export function tilesBetween(
	layout: GalleryLayout,
	block: MonthBlock,
	top: number,
	bottom: number
): { from: number; to: number } {
	const first = block.top + HEADER;
	const stride = layout.tile + GAP;
	const fromRow = Math.max(0, Math.floor((top - first) / stride));
	const toRow = Math.min(block.rows, Math.ceil((bottom - first) / stride));
	return { from: fromRow * layout.columns, to: Math.min(block.count, toRow * layout.columns) };
}

/**
 * The tile above or below one, as the eye reads it: the same column in the next row, which
 * may be in the next month; null at either end.
 */
export function verticalNeighbour(
	layout: GalleryLayout,
	month: number,
	index: number,
	direction: 1 | -1
): { month: number; index: number } | null {
	const block = layout.months[month];
	if (!block) return null;
	const column = index % layout.columns;
	const row = Math.floor(index / layout.columns) + direction;
	if (row >= 0 && row < block.rows) {
		return { month, index: Math.min(block.count - 1, row * layout.columns + column) };
	}
	const next = layout.months[month + direction];
	if (!next || next.count === 0) return null;
	const nextRow = direction === 1 ? 0 : next.rows - 1;
	return {
		month: month + direction,
		index: Math.min(next.count - 1, nextRow * layout.columns + column)
	};
}

const MONTH_NAMES = [
	'January',
	'February',
	'March',
	'April',
	'May',
	'June',
	'July',
	'August',
	'September',
	'October',
	'November',
	'December'
];

/** `2026-12` as `December 2026`. */
export function monthTitle(month: string): string {
	const [year, number] = month.split('-');
	return `${MONTH_NAMES[Number(number) - 1] ?? month} ${year}`;
}

/** The days of a `YYYY-MM` month, for a query's date range. */
export function monthRange(month: string): { from: string; to: string } {
	const [year, number] = month.split('-').map(Number);
	const last = new Date(Date.UTC(year, number, 0)).getUTCDate();
	return { from: `${month}-01`, to: `${month}-${String(last).padStart(2, '0')}` };
}

/** `YYYY-MM` of a local `date` such as `2026-12-26T14:03:11`. */
export function monthOf(date: string): string {
	return date.slice(0, 7);
}

export interface RailEntry {
	label: string;
	/** The newest month it jumps to. */
	month: string;
	/** The months it stands for, newest first. */
	months: string[];
}

/**
 * The rail beside the grid: the newest year by month, older years by year, as many as fit in
 * `room` entries; with less room, years alone, then every few years.
 */
export function railEntries(months: readonly string[], room: number): RailEntry[] {
	const years: RailEntry[] = [];
	for (const month of months) {
		const year = month.slice(0, 4);
		const last = years.at(-1);
		if (last?.label === year) last.months.push(month);
		else years.push({ label: year, month, months: [month] });
	}
	const [newest, ...older] = years;
	if (!newest) return [];
	const byMonth = newest.months.map((month) => ({
		label: MONTH_NAMES[Number(month.slice(5, 7)) - 1]?.slice(0, 3) ?? month,
		month,
		months: [month]
	}));
	if (byMonth.length + older.length <= room) return [...byMonth, ...older];
	if (years.length <= room) return years;
	const every = Math.ceil(years.length / Math.max(1, room));
	const kept: RailEntry[] = [];
	for (let at = 0; at < years.length; at += every) {
		const group = years.slice(at, at + every);
		kept.push({
			label: group[0].label,
			month: group[0].month,
			months: group.flatMap((year) => year.months)
		});
	}
	return kept;
}

/** A video's length as `0:42` or `1:02:05`. */
export function duration(ms: number): string {
	const total = Math.round(ms / 1000);
	const hours = Math.floor(total / 3600);
	const minutes = Math.floor((total % 3600) / 60);
	const seconds = String(total % 60).padStart(2, '0');
	return hours > 0
		? `${hours}:${String(minutes).padStart(2, '0')}:${seconds}`
		: `${minutes}:${seconds}`;
}
