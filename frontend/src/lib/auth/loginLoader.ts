import type { Component } from 'svelte';
import type { LoginMethodsStore } from './loginMethods.svelte.js';

export type LoginViewComponent = Component<{ loginMethods?: LoginMethodsStore }>;

export interface LoadedLogin {
	View: LoginViewComponent;
	loginMethods: LoginMethodsStore;
}

let cached: LoadedLogin | null = null;
let inflight: Promise<LoadedLogin> | null = null;

export function getLoadedLogin(): LoadedLogin | null {
	return cached;
}

/** Preloads the lazy login view and its auth methods before redirecting to /login. */
export function preloadLogin(): Promise<LoadedLogin> {
	if (cached) return Promise.resolve(cached);
	return (inflight ??= Promise.all([
		import('#lib/components/LoginView.svelte'),
		import('./loginMethods.svelte.js')
	])
		.then(async ([{ default: View }, { LoginMethodsStore: Store }]) => {
			const loginMethods = new Store();
			await loginMethods.load();
			cached = { View, loginMethods };
			return cached;
		})
		.catch((err) => {
			inflight = null;
			throw err;
		}));
}
