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
	me = $state<AccountMe | null>(null);
	loading = $state(false);
	error = $state<string | null>(null);
	accessRevision = $state(0);
	storageRevision = $state(0);
	private generation = 0;

	get isOwner(): boolean {
		return this.me?.role === 'owner' || Boolean(this.me?.isDevelopment);
	}

	get activeTransferCount(): number {
		const activeUploads = uploadQueue.store?.hasUploads ? 1 : 0;
		return jobsStore.active.length + activeUploads;
	}

	async load(): Promise<AccountMe | null> {
		const gen = this.generation;
		this.loading = true;
		this.error = null;
		try {
			const data = await apiRequest<AccountMe>('/auth/me');
			if (gen !== this.generation) return null;
			this.me = data;
			return data;
		} catch (err) {
			if (gen !== this.generation) return null;
			this.error = err instanceof Error ? err.message : 'Unable to load account details';
			return null;
		} finally {
			if (gen === this.generation) this.loading = false;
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
		this.me = null;
		this.error = null;
		websocketStore.disconnect();
		browseRequests.reset();
		clipboardStore.clear();
		shelfStore.resetForIdentitySwitch();
		jobsStore.reset();
		uploadQueue.store?.clearAll();
		settingsStore.clearSession();
	}

	clear(): void {
		this.generation += 1;
		this.me = null;
		this.error = null;
	}
}

export const accountStore = new AccountStore();
