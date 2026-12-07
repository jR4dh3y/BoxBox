import { apiRequest, setAccessToken, type AccessTokenResponse } from './client';

export interface SetupAccount {
	username: string;
	password: string;
	confirm: string;
	token: string;
}

/**
 * Create the first account and sign in.
 * POST /api/v1/auth/setup
 */
export async function completeSetup(account: SetupAccount): Promise<AccessTokenResponse> {
	const response = await apiRequest<AccessTokenResponse>('/auth/setup', {
		method: 'POST',
		body: account,
		skipAuth: true
	});
	setAccessToken(response.accessToken);
	return response;
}
