import assert from 'node:assert/strict';
import { afterEach, beforeEach, mock, test } from 'node:test';
import { swallowNextClick } from './longPress.js';

beforeEach(() => mock.timers.enable({ apis: ['setTimeout'] }));
afterEach(() => mock.timers.reset());

/** Whether a click sent to `target` now reaches the item under the finger. */
function clickLands(target: EventTarget): boolean {
	return target.dispatchEvent(new Event('click', { cancelable: true }));
}

test('the click after a long hold is swallowed, however long the finger rests', () => {
	const page = new EventTarget();
	swallowNextClick(page);
	mock.timers.tick(5000);
	page.dispatchEvent(new Event('pointerup'));
	assert.equal(clickLands(page), false, 'the lifted finger’s click picks nothing');
	assert.equal(clickLands(page), true, 'only that one click is swallowed');
});

test('no click after the lift leaves later clicks alone', () => {
	const page = new EventTarget();
	swallowNextClick(page);
	page.dispatchEvent(new Event('pointerup'));
	mock.timers.tick(1001);
	assert.equal(clickLands(page), true);
});

test('a new touch ends the wait', () => {
	const page = new EventTarget();
	swallowNextClick(page);
	page.dispatchEvent(new Event('pointerdown'));
	assert.equal(clickLands(page), true);
});
