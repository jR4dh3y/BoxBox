/** Client checks for the first-run form. The server applies the same rules. */

export interface SetupFields {
	username: string;
	password: string;
	confirm: string;
	token: string;
	tokenRequired: boolean;
}

const usernameMessage =
	'Username must be 1 to 64 characters without spaces at the ends or control characters';
const passwordMessage = 'Password must be at least 8 characters and at most 72 bytes';
const confirmMessage = 'Passwords do not match';
const tokenMessage = 'Enter the setup token from the server log.';

export function setupFieldError(fields: SetupFields): string | null {
	if (!validUsername(fields.username)) return usernameMessage;
	// bcrypt only uses the first 72 bytes, so a longer password would not be the one that was saved.
	if ([...fields.password].length < 8 || utf8Length(fields.password) > 72) return passwordMessage;
	if (fields.password !== fields.confirm) return confirmMessage;
	if (fields.tokenRequired && fields.token.trim() === '') return tokenMessage;
	return null;
}

function validUsername(name: string): boolean {
	if (name.length === 0 || utf8Length(name) > 64 || name !== name.trim()) return false;
	for (const char of name) {
		const code = char.codePointAt(0) ?? 0;
		if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return false;
	}
	return true;
}

function utf8Length(value: string): number {
	return new TextEncoder().encode(value).length;
}
