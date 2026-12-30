import assert from 'node:assert/strict';
import { test } from 'node:test';
import { clearTokens, setAccessToken } from '#lib/api/client.js';
import type { ProfileArt } from '#lib/api/profile.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { profileArtStore } from './profileArt.svelte.js';

const roseArt: ProfileArt = {
	photo: '',
	cover: { kind: 'emoji', emoji: ['🍒', '❤️'], layout: 'wave', color: 'rose', size: 8 }
};

test('profileArtStore caches per session, revalidates, and clears on session teardown', async () => {
	let requests = 0;
	let currentResponse: ProfileArt = roseArt;
	const server = Bun.serve({
		port: 0,
		fetch(request) {
			assert.equal(new URL(request.url).pathname, '/api/v1/auth/me/profile');
			requests++;
			return Response.json(currentResponse);
		}
	});
	setAccessToken('session-a');
	const previousWindow = globalThis.window;
	Object.assign(globalThis, { window: { location: { origin: server.url.origin } } });
	settingsStore.clearSession();
	try {
		assert.equal(profileArtStore.current.kind, 'idle');
		await profileArtStore.load();
		assert.equal(requests, 1);
		assert.deepEqual(profileArtStore.art, roseArt);

		// Revalidating keeps the cached art visible instead of flashing back to loading/default.
		const nextArt: ProfileArt = {
			photo: '',
			cover: { kind: 'emoji', emoji: ['🌸'], layout: 'orbit', color: 'mint', size: 6 }
		};
		currentResponse = nextArt;
		const refreshPromise = profileArtStore.load();
		assert.deepEqual(profileArtStore.art, roseArt);
		assert.equal(profileArtStore.isLoading, false);
		await refreshPromise;
		assert.deepEqual(profileArtStore.art, nextArt);

		// A newer set() published while a background load() is still in flight wins over the stale read.
		let releaseStale!: (res: Response) => void;
		const staleResponse = new Promise<Response>((resolve) => {
			releaseStale = resolve;
		});
		const savedArt: ProfileArt = {
			photo: '',
			cover: { kind: 'emoji', emoji: ['🦊'], layout: 'grid', color: 'peach', size: 5 }
		};
		server.reload({
			fetch() {
				return staleResponse;
			}
		});
		const staleLoad = profileArtStore.load();
		profileArtStore.set(savedArt);
		releaseStale(Response.json(roseArt));
		await staleLoad;
		assert.deepEqual(profileArtStore.art, savedArt);

		// Clearing the session (logout / account switch) immediately drops cached art.
		settingsStore.clearSession();
		assert.equal(profileArtStore.current.kind, 'idle');
		assert.equal(profileArtStore.art, undefined);
	} finally {
		settingsStore.clearSession();
		Object.assign(globalThis, { window: previousWindow });
		clearTokens();
		server.stop(true);
	}
});
