import { apiRequest, setAccessToken } from './client';
import { nonEmptyString, record } from './parse';

export interface OwnerCredentials {
	username: string;
	password: string;
	confirm: string;
	token: string;
	avatar?: string;
}

export type SetupErrorField = 'username' | 'password' | 'confirm' | 'token' | 'form';

export interface SetupFieldError {
	field: SetupErrorField;
	message: string;
}

export function setupFieldError(
	{ username, password, confirm, token }: OwnerCredentials,
	tokenRequired: boolean
): SetupFieldError | null {
	const encoder = new TextEncoder();
	if (!username || encoder.encode(username).length > 64 || /\p{Cc}/u.test(username)) {
		return {
			field: 'username',
			message: 'Use 1–64 bytes without control characters'
		};
	}
	if ([...password].length < 8 || encoder.encode(password).length > 72) {
		return {
			field: 'password',
			message: 'Use 8–72 characters'
		};
	}
	if (password !== confirm) {
		return {
			field: 'confirm',
			message: 'Passwords do not match'
		};
	}
	if (tokenRequired && !token.trim()) {
		return {
			field: 'token',
			message: 'Enter the setup token'
		};
	}
	return null;
}

export function setupError(credentials: OwnerCredentials, tokenRequired: boolean): string {
	const err = setupFieldError(credentials, tokenRequired);
	if (!err) return '';
	switch (err.field) {
		case 'username':
			return 'Use a username of 1 to 64 bytes without control characters.';
		case 'password':
			return 'Password must be at least 8 characters and at most 72 bytes';
		case 'token':
			return 'Enter the setup token from the server log.';
		default:
			return err.message;
	}
}

export async function createOwner(body: OwnerCredentials): Promise<void> {
	const result = record(
		await apiRequest('/auth/setup', { method: 'POST', body, skipAuth: true }),
		'setup'
	);
	setAccessToken(nonEmptyString(result.accessToken, 'setup access token'));
}
