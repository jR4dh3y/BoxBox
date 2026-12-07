import assert from 'node:assert/strict';
import { test } from 'node:test';
import { setupFieldError, type SetupFields } from './setup';

function fields(overrides: Partial<SetupFields> = {}): SetupFields {
	return {
		username: 'admin',
		password: 'setup-password',
		confirm: 'setup-password',
		token: '',
		tokenRequired: false,
		...overrides
	};
}

test('setup accepts a username, a matching password, and a token only when one is required', () => {
	assert.equal(setupFieldError(fields()), null);
	assert.equal(setupFieldError(fields({ tokenRequired: true, token: '0123456789abcdef' })), null);
	assert.match(setupFieldError(fields({ username: ' admin' })) ?? '', /Username/);
	assert.match(setupFieldError(fields({ username: '' })) ?? '', /Username/);
	assert.match(setupFieldError(fields({ password: 'short', confirm: 'short' })) ?? '', /Password/);
	assert.match(
		setupFieldError(fields({ password: 'setup-password', confirm: 'setup-passwort' })) ?? '',
		/do not match/
	);
	assert.match(setupFieldError(fields({ tokenRequired: true, token: '   ' })) ?? '', /token/);
	assert.equal(setupFieldError(fields({ token: '' })), null);
});
