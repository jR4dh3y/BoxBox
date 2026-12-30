import { apiRequest, setAccessToken } from './client';
import { nonEmptyString, record } from './parse';

interface OwnerCredentials {
	username: string;
	password: string;
	confirm: string;
	token: string;
}

export function setupError(
	{ username, password, confirm, token }: OwnerCredentials,
	tokenRequired: boolean
): string {
	const encoder = new TextEncoder();
	if (!username || encoder.encode(username).length > 64 || /\p{Cc}/u.test(username)) {
		return 'Use a username of 1 to 64 bytes without control characters.';
	}
	if ([...password].length < 8 || encoder.encode(password).length > 72) {
		return 'Password must be at least 8 characters and at most 72 bytes';
	}
	if (password !== confirm) return 'Passwords do not match';
	if (tokenRequired && !token.trim()) return 'Enter the setup token from the server log.';
	return '';
}

export async function createOwner(body: OwnerCredentials): Promise<void> {
	const result = record(
		await apiRequest('/auth/setup', { method: 'POST', body, skipAuth: true }),
		'setup'
	);
	setAccessToken(nonEmptyString(result.accessToken, 'setup access token'));
}
