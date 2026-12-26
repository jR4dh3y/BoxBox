import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { StartingPoint, savedDismissals, welcomeStepsForRole } from './startingPoint.svelte';

describe('First-run welcome', () => {
	test('owners review storage and invite people, members see their folders', () => {
		assert.deepEqual(welcomeStepsForRole(true), ['storage', 'people', 'desktop']);
		assert.deepEqual(welcomeStepsForRole(false), ['welcome', 'desktop']);
	});

	test('a blocked storage write still dismisses this sign-in without hiding the next one', () => {
		let session = new AbortController().signal;
		const state = new StartingPoint({ has: () => false, add: () => {} }, () => session);
		assert.equal(state.shouldAutoOpen('alice'), true);
		state.dismiss('alice');
		assert.equal(state.shouldAutoOpen('alice'), false);
		session = new AbortController().signal;
		assert.equal(state.shouldAutoOpen('bob'), true);
	});

	test('dismissals are saved per account in browser storage', () => {
		const previous = { window: globalThis.window, localStorage: globalThis.localStorage };
		const values = new Map<string, string>();
		Object.assign(globalThis, {
			window: {},
			localStorage: {
				getItem: (key: string) => values.get(key) ?? null,
				setItem: (key: string, value: string) => void values.set(key, value),
				removeItem: (key: string) => void values.delete(key)
			}
		});
		try {
			assert.equal(savedDismissals.has('alice'), false);
			savedDismissals.add('alice');
			assert.equal(savedDismissals.has('alice'), true);
			assert.equal(savedDismissals.has('bob'), false);
			assert.deepEqual([...values.keys()], ['boxbox_starting_point:alice']);

			// Browsers can refuse storage; the card then shows again instead of failing.
			Object.assign(globalThis, {
				localStorage: {
					getItem: () => {
						throw new Error('denied');
					},
					setItem: () => {
						throw new Error('denied');
					}
				}
			});
			assert.equal(savedDismissals.has('alice'), false);
			assert.doesNotThrow(() => savedDismissals.add('alice'));
		} finally {
			Object.assign(globalThis, previous);
		}
	});
});
