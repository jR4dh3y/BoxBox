/**
 * Remembered identities per server origin and safe multi-account switching.
 * Lazy-loaded from Settings -> Account so the initial browse bundle stays lean.
 */

import { login as apiLogin, logout as apiLogout } from '#lib/api/auth.js';
import { ApiRequestError } from '#lib/api/client.js';
import { accountStore } from '#lib/stores/account.svelte.js';

export interface RememberedIdentity {
	serverOrigin: string;
	serverName: string;
	username: string;
	displayName: string;
	role: 'owner' | 'member';
	lastUsedAt: string;
}

const STORAGE_KEY = 'boxbox.v07.rememberedIdentities';

export function currentOrigin(): string {
	return typeof window === 'undefined' ? 'local' : window.location.origin;
}

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === 'object' && value !== null;
}

export function loadRememberedIdentities(): RememberedIdentity[] {
	if (typeof window === 'undefined') return [];
	try {
		const raw = window.localStorage.getItem(STORAGE_KEY);
		if (!raw) return [];
		const parsed: unknown = JSON.parse(raw);
		if (!Array.isArray(parsed)) return [];
		const out: RememberedIdentity[] = [];
		for (const item of parsed) {
			if (
				isRecord(item) &&
				typeof item.serverOrigin === 'string' &&
				typeof item.username === 'string'
			) {
				out.push({
					serverOrigin: item.serverOrigin,
					serverName: typeof item.serverName === 'string' ? item.serverName : 'Home server',
					username: item.username,
					displayName: typeof item.displayName === 'string' ? item.displayName : item.username,
					role: item.role === 'owner' ? 'owner' : 'member',
					lastUsedAt:
						typeof item.lastUsedAt === 'string' ? item.lastUsedAt : new Date().toISOString()
				});
			}
		}
		return out;
	} catch {
		return [];
	}
}

function saveRemembered(items: RememberedIdentity[]): void {
	if (typeof window === 'undefined') return;
	try {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify(items));
	} catch {
		// Storage may be unavailable in private browsing modes.
	}
}

export function rememberIdentity(identity: RememberedIdentity): RememberedIdentity[] {
	const existing = loadRememberedIdentities().filter(
		(item) => !(item.serverOrigin === identity.serverOrigin && item.username === identity.username)
	);
	const next = [identity, ...existing].slice(0, 20);
	saveRemembered(next);
	return next;
}

export function forgetRememberedIdentity(
	username: string,
	serverOrigin = currentOrigin()
): RememberedIdentity[] {
	const next = loadRememberedIdentities().filter(
		(item) => !(item.serverOrigin === serverOrigin && item.username === username)
	);
	saveRemembered(next);
	return next;
}

export function rememberedForCurrentServer(): RememberedIdentity[] {
	const origin = currentOrigin();
	return loadRememberedIdentities()
		.filter((item) => item.serverOrigin === origin)
		.sort((a, b) => b.lastUsedAt.localeCompare(a.lastUsedAt));
}

export async function switchAccountTo(
	username: string,
	password: string
): Promise<{ ok: true } | { ok: false; message: string }> {
	accountStore.teardownClientState();
	try {
		await apiLogout();
	} catch {
		// Previous session may already be expired or revoked.
	}
	try {
		await apiLogin(username.trim(), password);
		const me = await accountStore.load();
		if (me && !me.isDevelopment && me.username) {
			rememberIdentity({
				serverOrigin: currentOrigin(),
				serverName: me.serverName || 'Home server',
				username: me.username,
				displayName: me.displayName || me.username,
				role: me.role,
				lastUsedAt: new Date().toISOString()
			});
		}
		return { ok: true };
	} catch (err) {
		accountStore.teardownClientState();
		const message =
			err instanceof ApiRequestError
				? err.message
				: err instanceof Error
					? err.message
					: 'Unable to sign in as that account.';
		return { ok: false, message };
	}
}
