import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
	FITTED,
	MAX_SCALE,
	follow,
	pan,
	pans,
	placement,
	scaleOf,
	toggle,
	turned,
	zoomBy,
	zoomTo,
	type Rect
} from './zoom';

const room: Rect = { x: 0, y: 0, width: 400, height: 300 };
const center = { x: 200, y: 150 };
const photo = { width: 800, height: 600 };

describe('quick look zoom', () => {
	test('a picture opens fitted and small ones keep their size', () => {
		assert.deepEqual(placement(FITTED, { width: 800, height: 300 }, room), {
			x: 0,
			y: 75,
			width: 400,
			height: 150
		});
		assert.equal(placement(FITTED, { width: 40, height: 20 }, room).width, 40);
		assert.equal(pans(FITTED, { width: 800, height: 300 }, room), false);
	});

	test('zooming keeps the point under the pointer', () => {
		const anchor = { x: 300, y: 100 };
		const before = placement(FITTED, photo, room);
		const zoom = zoomBy(FITTED, 2, anchor, photo, room);
		const after = placement(zoom, photo, room);
		assert.equal(after.width, before.width * 2);
		const share = (rect: Rect) => [
			(anchor.x - rect.x) / rect.width,
			(anchor.y - rect.y) / rect.height
		];
		const [a, b] = [share(before), share(after)];
		assert.ok(Math.abs(a[0] - b[0]) < 1e-9 && Math.abs(a[1] - b[1]) < 1e-9);
		assert.equal(pans(zoom, photo, room), true);
	});

	test('a zoomed picture never leaves its room and zooming out fits it again', () => {
		let zoom = zoomTo(FITTED, 1, center, photo, room);
		zoom = pan(zoom, { x: 10_000, y: -10_000 }, photo, room);
		const rect = placement(zoom, photo, room);
		assert.deepEqual([rect.x, rect.y], [0, -300]);
		assert.equal(zoomBy(zoom, 0.01, center, photo, room).kind, 'fitted');
		assert.equal(scaleOf(zoomBy(zoom, 1000, center, photo, room), photo, room), MAX_SCALE);
	});

	test('a panned picture stays in a room that grows', () => {
		let zoom = zoomTo(FITTED, 1, center, photo, room);
		zoom = pan(zoom, { x: 200, y: 0 }, photo, room);
		const large: Rect = { x: 0, y: 0, width: 1000, height: 800 };
		zoom = follow(zoom, photo, large);
		const rect = placement(zoom, photo, large);
		assert.deepEqual([rect.x, rect.y], [100, 100]);
		assert.equal(scaleOf(zoom, photo, large), 1);
	});

	test('a turned zoom keeps its scale and turns its offset', () => {
		const zoom = pan(zoomTo(FITTED, 1, center, photo, room), { x: 30, y: -10 }, photo, room);
		const once = turned(zoom, true);
		assert.deepEqual(once, { kind: 'zoomed', scale: 1, offset: { x: 10, y: 30 } });
		assert.deepEqual(turned(once, false), zoom);
		assert.equal(turned(FITTED, true).kind, 'fitted');
	});

	test('a double click goes to full size and back', () => {
		const zoom = toggle(FITTED, center, photo, room);
		assert.equal(scaleOf(zoom, photo, room), 1);
		assert.equal(toggle(zoom, center, photo, room).kind, 'fitted');
		const small = { width: 100, height: 50 };
		assert.equal(scaleOf(toggle(FITTED, center, small, room), small, room), 2);
	});
});
