import assert from 'node:assert/strict';
import { test } from 'node:test';
import { setupError } from './setup';

const owner = { username: 'mira', password: '🗝'.repeat(8), confirm: '🗝'.repeat(8), token: '' };

test('first-run validation follows the server token requirement', () => {
	assert.equal(setupError(owner, false), '');
	assert.match(setupError({ ...owner, token: '  ' }, true), /setup token/);
	assert.equal(setupError({ ...owner, token: 'example' }, true), '');
});

test('owner credentials count password characters and cap UTF-8 bytes', () => {
	const validate = (password: string) =>
		setupError({ ...owner, password, confirm: password }, false);
	assert.match(validate('🗝'.repeat(7)), /8 characters/);
	assert.equal(validate('🗝'.repeat(18)), '');
	assert.match(validate('🗝'.repeat(19)), /72 bytes/);
	assert.match(setupError({ ...owner, confirm: 'different' }, false), /do not match/);
	for (const username of ['', 'a\u0081b', 'é'.repeat(33)]) {
		assert.match(setupError({ ...owner, username }, false), /username/);
	}
	assert.equal(setupError({ ...owner, username: 'é'.repeat(32) }, false), '');
});
