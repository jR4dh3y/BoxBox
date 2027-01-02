import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { MonthQueue } from './monthQueue';

describe('MonthQueue retry scheduling', () => {
	test('reports remaining delay until a failed visible month can retry', () => {
		const queue = new MonthQueue(3, 5000);
		queue.want(new Map([['2026-12', 20]]));
		assert.deepEqual(
			queue.take(() => undefined, 1000),
			['2026-12']
		);
		queue.done('2026-12', false, 1500);
		// Immediately after failure, take skips it and nextRetryIn reports the 5s wait.
		assert.deepEqual(
			queue.take(() => undefined, 1500),
			[]
		);
		assert.equal(
			queue.nextRetryIn(() => undefined, 1500),
			5000
		);
		assert.equal(
			queue.nextRetryIn(() => undefined, 4000),
			2500
		);
		assert.equal(
			queue.nextRetryIn(() => undefined, 6500),
			0
		);
		// Once the delay passes, take picks it up again.
		assert.deepEqual(
			queue.take(() => undefined, 6500),
			['2026-12']
		);
		// While in flight, no timer is needed.
		assert.equal(
			queue.nextRetryIn(() => undefined, 6500),
			null
		);
	});
});
