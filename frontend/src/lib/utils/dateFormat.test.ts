import assert from 'node:assert/strict';
import { test } from 'node:test';
import { calendarDate, fileDate, fullDate, parseDateFormat } from './dateFormat';
import { GRID_STEPS, gridMetrics } from '#lib/browse/zoom.js';
import {
	columnDefaults,
	columnSpecs,
	newLayout,
	type Column,
	type ColumnLayout
} from '#lib/browse/columns.js';

// Local times, so the expectations hold in any time zone.
const NOW = new Date(2026, 11, 18, 9, 30);
const TODAY = new Date(2026, 11, 18, 8, 5);
const THIS_YEAR = new Date(2026, 11, 14, 14, 59);
const LAST_YEAR = new Date(2025, 0, 3, 7, 4);

test('a saved date format reads as itself, and anything else as the default', () => {
	assert.equal(parseDateFormat('iso'), 'iso');
	assert.equal(parseDateFormat('default'), 'default');
	for (const value of [undefined, null, 'ISO', 'us', 1, {}]) {
		assert.equal(parseDateFormat(value), 'default');
	}
});

test('the default listing date keeps its shape, and can add the time', () => {
	assert.equal(fileDate(TODAY, 'default', false, NOW), 'Today 8:05 AM');
	assert.equal(fileDate(THIS_YEAR, 'default', false, NOW), 'Dec 14');
	assert.equal(fileDate(LAST_YEAR, 'default', false, NOW), 'Jan 3, 2025');
	assert.equal(fileDate(TODAY, 'default', true, NOW), 'Today 8:05 AM');
	assert.equal(fileDate(THIS_YEAR, 'default', true, NOW), 'Dec 14, 2:59 PM');
	assert.equal(fileDate(LAST_YEAR, 'default', true, NOW), 'Jan 3, 2025, 7:04 AM');
});

test('the ISO listing date is always the whole day, in 24-hour time', () => {
	assert.equal(fileDate(TODAY, 'iso', false, NOW), '2026-12-18');
	assert.equal(fileDate(THIS_YEAR, 'iso', false, NOW), '2026-12-14');
	assert.equal(fileDate(LAST_YEAR, 'iso', false, NOW), '2025-01-03');
	assert.equal(fileDate(THIS_YEAR, 'iso', true, NOW), '2026-12-14 14:59');
	assert.equal(fileDate(LAST_YEAR, 'iso', true, NOW), '2025-01-03 07:04');
});

test('full and calendar dates follow the format', () => {
	assert.equal(fullDate(THIS_YEAR, 'iso'), '2026-12-14 14:59');
	assert.equal(calendarDate(THIS_YEAR, 'iso'), '2026-12-14');
	assert.equal(
		fullDate(THIS_YEAR, 'default'),
		new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(
			THIS_YEAR
		)
	);
	assert.equal(fullDate(THIS_YEAR.toISOString(), 'iso'), '2026-12-14 14:59');
});

test('a date that does not parse reads as unknown', () => {
	assert.equal(fileDate('not a date', 'iso', true), '-');
	assert.equal(fileDate('not a date', 'default', false), '-');
	assert.equal(fullDate('not a date', 'iso'), 'Unknown');
	assert.equal(calendarDate('not a date', 'default'), 'Unknown');
});

test('date columns widen while List view shows times, and a width sized by hand wins', () => {
	const width = (layout: ColumnLayout, times: boolean, column: Column) =>
		columnSpecs(layout, columnDefaults(times)).find((spec) => spec.column === column)?.width;
	const all: ColumnLayout = { ...newLayout(), shown: ['size', 'modified', 'expiry'] };
	assert.deepEqual(width(all, false, 'modified'), { kind: 'fixed', width: 176 });
	assert.deepEqual(width(all, true, 'modified'), { kind: 'fixed', width: 200 });
	assert.deepEqual(width(all, true, 'expiry'), { kind: 'fixed', width: 200 });
	assert.deepEqual(width(all, true, 'size'), { kind: 'fixed', width: 96 });
	const sized: ColumnLayout = { ...all, widths: { modified: 150 } };
	assert.deepEqual(width(sized, true, 'modified'), { kind: 'fixed', width: 150 });
});

test('a grid that shows dates is one line taller at every zoom step', () => {
	GRID_STEPS.forEach((step, index) => {
		assert.deepEqual(gridMetrics(index), step);
		assert.deepEqual(gridMetrics(index, true), { ...step, rowHeight: step.rowHeight + 14 });
	});
});

test('a time zone change while open moves every format together', () => {
	const zone = process.env.TZ;
	const instant = '2026-12-14T23:30:00Z';
	const later = new Date('2026-12-20T12:00:00Z');
	try {
		process.env.TZ = 'UTC';
		assert.equal(fileDate(instant, 'default', false, later), 'Dec 14');
		process.env.TZ = 'Asia/Kolkata';
		assert.equal(fileDate(instant, 'iso', false, later), '2026-12-15');
		assert.equal(fileDate(instant, 'default', false, later), 'Dec 15');
	} finally {
		if (zone === undefined) delete process.env.TZ;
		else process.env.TZ = zone;
	}
});
