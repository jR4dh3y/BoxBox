import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { clearTokens } from '#lib/api/client.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { requestStartingPoint, startingPointRequest } from './request.svelte';
import {
	StartingPoint,
	savedDismissals,
	welcomeStepsForRole,
	type Dismissals,
	type Session
} from './startingPoint.svelte';

function memoryDismissals(): Dismissals & { users: Set<string> } {
	const users = new Set<string>();
	return { users, has: (user) => users.has(user), add: (user) => void users.add(user) };
}

/** A sign-in of `user`; each call to `signIn` is a new one. */
function signIn(user: string): Session {
	return { user, signal: new AbortController().signal };
}

const cardFor = (dismissals: Dismissals, session: () => Session) =>
	new StartingPoint(dismissals, { session: null }, session);

describe('Choose a starting point', () => {
	test('shows once per person until they pick an option or skip it', () => {
		const dismissals = memoryDismissals();
		const alice = signIn('alice');
		const card = cardFor(dismissals, () => alice);
		assert.equal(card.view, 'choices');

		card.dismiss();
		assert.equal(card.view, 'hidden');
		assert.deepEqual([...dismissals.users], ['alice']);
		// The next sign-in or reload reads the saved dismissal.
		const again = signIn('alice');
		assert.equal(cardFor(dismissals, () => again).view, 'hidden');
	});

	test('Add location reopens it after it was put away', () => {
		clearTokens();
		const dismissals = memoryDismissals();
		dismissals.add('dev');
		const card = new StartingPoint(dismissals);
		assert.equal(card.view, 'hidden');
		assert.equal(card.requested, false);

		// The sidebar asks through the shared request, here in a development session.
		requestStartingPoint();
		assert.equal(startingPointRequest.session, settingsStore.sessionSignal);
		assert.equal(card.view, 'choices');
		assert.equal(card.requested, true, 'a card someone asked for takes focus when it shows');
		card.dismiss();
		assert.equal(card.view, 'hidden');
		assert.equal(card.requested, false);
		assert.equal(startingPointRequest.session, null);
	});

	test('the Google Drive choice opens the desktop screen and counts as seen', () => {
		const dismissals = memoryDismissals();
		const alice = signIn('alice');
		const card = cardFor(dismissals, () => alice);

		card.connectOnComputer();
		assert.equal(card.view, 'desktop');
		const again = signIn('alice');
		assert.equal(cardFor(dismissals, () => again).view, 'hidden');

		card.reopen();
		assert.equal(card.view, 'choices', 'Back returns to the choices');
		assert.equal(card.requested, true);
		card.connectOnComputer();
		assert.equal(card.view, 'desktop');
		card.dismiss();
		assert.equal(card.view, 'hidden', 'Done puts it away');
	});

	test('Add location during one sign-in does not show the card after the next', () => {
		const dismissals = memoryDismissals();
		dismissals.add('alice');
		dismissals.add('bob');
		let session = signIn('alice');
		const card = cardFor(dismissals, () => session);
		card.reopen();
		assert.equal(card.view, 'choices');

		session = signIn('bob');
		assert.equal(card.view, 'hidden');
		session = signIn('alice');
		assert.equal(card.view, 'hidden', 'signing in again starts afresh');
		session = signIn('carol');
		assert.equal(card.view, 'choices', 'carol has not seen it yet');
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

	test('selects role-appropriate Welcome wizard steps and avoids auto-open loops on Add location', () => {
		assert.deepEqual(welcomeStepsForRole(true, false, false), [
			'welcome',
			'storage',
			'people',
			'desktop'
		]);
		assert.deepEqual(welcomeStepsForRole(true, true, false), ['storage', 'people', 'desktop']);
		assert.deepEqual(welcomeStepsForRole(true, false, true), ['storage', 'desktop']);
		assert.deepEqual(welcomeStepsForRole(false, false, false), ['welcome', 'desktop']);
		assert.deepEqual(welcomeStepsForRole(false, false, true), ['desktop']);

		const dismissals = memoryDismissals();
		dismissals.add('alice');
		const alice = signIn('alice');
		const state = cardFor(dismissals, () => alice);
		assert.equal(state.shouldAutoOpen, false);
		state.reopen();
		assert.equal(state.requested, true);
		assert.equal(
			state.shouldAutoOpen,
			false,
			're-opening via Add location must not cause /browse to auto-redirect on browser Back'
		);
	});
});
