/**
 * Active account identity, role, revisions, and client state teardown.
 * Remembered profile switching lives in `#lib/settings/accountSwitch.ts` (lazy-loaded).
 */

import type { AccountMe } from '#lib/api/people.js';
import { apiRequest } from '#lib/api/client.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';
import { clipboardStore } from './clipboard.svelte.js';
import { jobsStore } from './jobs.svelte.js';
import { settingsStore } from './settings.svelte.js';
import { uploadQueue } from './uploadQueue.svelte.js';
import { shelfStore } from './shelf.svelte.js';
import { websocketStore } from './websocket.svelte.js';

class AccountStore {
	// Undefined until the first response, null if the account could not be loaded.
	me = $state<AccountMe | null>();
	accessRevision = $state(0);
	storageRevision = $state(0);
	private generation = 0;

	get isOwner(): boolean {
		return this.me?.role === 'owner' || Boolean(this.me?.isDevelopment);
	}

	async load(): Promise<AccountMe | null> {
		const gen = this.generation;
		try {
			const data = await apiRequest<AccountMe>('/auth/me');
			if (gen !== this.generation) return null;
			return (this.me = data);
		} catch {
			if (gen === this.generation) this.me ??= null;
			return null;
		}
	}

	bumpAccessRevision(): void {
		this.accessRevision += 1;
	}

	bumpStorageRevision(): void {
		this.storageRevision += 1;
	}

	teardownClientState(): void {
		this.generation += 1;
		this.me = undefined;
		websocketStore.disconnect();
		browseRequests.reset();
		clipboardStore.clear();
		shelfStore.resetForIdentitySwitch();
		jobsStore.reset();
		uploadQueue.store?.clearAll();
		settingsStore.clearSession();
	}
}

export const accountStore = new AccountStore();
