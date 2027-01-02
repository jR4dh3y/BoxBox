import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
	GAP,
	HEADER,
	MONTH_END,
	duration,
	galleryLayout,
	monthAt,
	monthRange,
	monthTitle,
	monthsBetween,
	railEntries,
	tilePosition,
	tilesBetween,
	verticalNeighbour
} from './months';

const months = [
	{ month: '2026-12', count: 214 },
	{ month: '2026-11', count: 88 },
	{ month: '2025-07', count: 3 }
];

describe('galleryLayout', () => {
	test('fills the width with square tiles and stacks the months from their counts', () => {
		const layout = galleryLayout(months, 1000, 1);
		assert.equal(layout.columns, 8);
		assert.equal(layout.tile, (1000 - 7 * GAP) / 8);
		const [december, november, july] = layout.months;
		assert.equal(december.rows, 27);
		assert.equal(december.height, HEADER + 27 * layout.tile + 26 * GAP + MONTH_END);
		assert.equal(november.top, december.height);
		assert.equal(july.top, december.height + november.height);
		assert.equal(layout.height, july.top + july.height);
	});

	test('a phone shows three tiles across', () => {
		assert.equal(galleryLayout(months, 310, 1).columns, 3);
	});

	test('twenty thousand photos lay out without loading any of them', () => {
		const many = Array.from({ length: 200 }, (_, at) => ({
			month: `${2026 - Math.floor(at / 12)}-${String(12 - (at % 12)).padStart(2, '0')}`,
			count: 100
		}));
		const layout = galleryLayout(many, 1000, 1);
		const visible = monthsBetween(layout, layout.height / 2, layout.height / 2 + 800);
		assert.ok(visible.length >= 1 && visible.length <= 3);
	});
});

describe('finding tiles', () => {
	const layout = galleryLayout(months, 1000, 1);
	const [december, november] = layout.months;

	test('tile positions and the rows a scroll window reaches', () => {
		const ninth = tilePosition(layout, december, 9);
		assert.deepEqual([ninth.row, ninth.column], [1, 1]);
		assert.equal(ninth.top, HEADER + layout.tile + GAP);
		const window = tilesBetween(layout, december, 0, HEADER + 2 * layout.tile);
		assert.deepEqual(window, { from: 0, to: 16 });
		assert.equal(monthAt(layout, november.top + 1)?.month, '2026-11');
		assert.equal(monthAt(layout, layout.height + 500)?.month, '2025-07');
	});

	test('up and down keep the column and cross into the next month', () => {
		// December's last row holds 214 - 26 * 8 = 6 tiles.
		assert.deepEqual(verticalNeighbour(layout, 0, 3, 1), { month: 0, index: 11 });
		assert.deepEqual(verticalNeighbour(layout, 0, 210, 1), { month: 1, index: 2 });
		assert.deepEqual(verticalNeighbour(layout, 0, 205, 1), { month: 0, index: 213 });
		assert.deepEqual(verticalNeighbour(layout, 1, 7, -1), { month: 0, index: 213 });
		assert.equal(verticalNeighbour(layout, 0, 2, -1), null);
		assert.equal(verticalNeighbour(layout, 2, 1, 1), null);
	});
});

describe('months', () => {
	test('titles and ranges', () => {
		assert.equal(monthTitle('2026-12'), 'December 2026');
		assert.deepEqual(monthRange('2024-02'), { from: '2024-02-01', to: '2024-02-29' });
		assert.deepEqual(monthRange('2026-12'), { from: '2026-12-01', to: '2026-12-31' });
	});

	test('the rail lists the newest year by month and older years by year, as room allows', () => {
		const list = ['2026-12', '2026-11', '2026-10', '2025-06', '2024-01', '2023-05', '2023-02'];
		assert.deepEqual(
			railEntries(list, 20).map((entry) => entry.label),
			['Dec', 'Nov', 'Oct', '2025', '2024', '2023']
		);
		assert.deepEqual(
			railEntries(list, 4).map((entry) => entry.label),
			['2026', '2025', '2024', '2023']
		);
		const squeezed = railEntries(list, 2);
		assert.deepEqual(
			squeezed.map((entry) => [entry.label, entry.month]),
			[
				['2026', '2026-12'],
				['2024', '2024-01']
			]
		);
		assert.ok(squeezed[1].months.includes('2023-02'));
		assert.deepEqual(railEntries([], 10), []);
	});

	test('video lengths', () => {
		assert.equal(duration(42_000), '0:42');
		assert.equal(duration(75_400), '1:15');
		assert.equal(duration(3_725_000), '1:02:05');
	});
});
