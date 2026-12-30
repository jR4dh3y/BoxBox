import {
	rescanStorage,
	storageDrives,
	type MissingDriveDiagnostic,
	type StorageDrive
} from '#lib/api/storage.js';
import { browseRequests } from '#lib/browse/requests.svelte.js';

/** Keeps detected drives and Missing-a-drive state alive across wizard steps. */
export class WelcomeStorage {
	drives = $state<StorageDrive[] | null>(null);
	busy = $state(false);
	error = $state('');
	expanded = $state(false);
	path = $state('');
	readOnly = $state(false);
	check = $state<Promise<MissingDriveDiagnostic> | null>(null);

	async refresh(rescan: boolean, signal?: AbortSignal): Promise<boolean> {
		this.busy = true;
		this.error = '';
		try {
			if (rescan) await rescanStorage();
			const result = await storageDrives(signal);
			if (!signal?.aborted) {
				this.drives = result;
				if (rescan) this.check = null;
			}
			if (rescan) void browseRequests.changed();
			return true;
		} catch (err) {
			if (!signal?.aborted) {
				this.error = err instanceof Error ? err.message : 'Unable to check storage.';
			}
			return false;
		} finally {
			if (!signal?.aborted) this.busy = false;
		}
	}
}
