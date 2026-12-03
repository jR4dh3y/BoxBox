/**
 * The signed-in account's share links by path, for the Shared and Expiry columns. Each server
 * is read on its own, when a list confirms a folder on it and after a share dialog changes a
 * link there, so a link made in another window shows up on the next load.
 */
import { isLocalDesktop } from '#lib/api/desktop.js';
import { parseRemotePath } from '#lib/api/remotePaths.js';
import { listSharesOn } from '#lib/api/shareManagement.js';
import { shareStatuses, type ShareStatus } from '#lib/browse/shareStatus.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';

/** This instance (`local`) or a saved server's ID. */
function serverOf(path: string): string {
	const source = parseRemotePath(path);
	return source.kind === 'remote' ? source.serverId : 'local';
}

/** A server's read in flight, and whether another was asked for while it ran. */
interface Read {
	again: boolean;
}

class ShareStatusStore {
	private statuses = $state.raw<ReadonlyMap<string, ReadonlyMap<string, ShareStatus>>>(new Map());
	// Reactive so rows drawn before the first read update when it arrives.
	private session = $state.raw<AbortSignal | null>(null);
	/** At most one read per server runs; asking during it queues one more. */
	private reads: Partial<Record<string, Read>> = {};

	get(path: string): ShareStatus | undefined {
		// Nothing read for an account that has since signed out is shown.
		if (this.session !== settingsStore.sessionSignal) return undefined;
		return this.statuses.get(serverOf(path))?.get(path);
	}

	/** Reads the links of the server `path` is on. */
	refresh(path: string): void {
		const signal = settingsStore.sessionSignal;
		if (this.session !== signal) {
			this.session = signal;
			this.statuses = new Map();
			this.reads = {};
		}
		const server = serverOf(path);
		// The local desktop server's own links cannot be opened from outside this computer.
		if (server === 'local' && isLocalDesktop()) return;
		const running = this.reads[server];
		if (running) {
			running.again = true;
			return;
		}
		const read: Read = { again: false };
		this.reads[server] = read;
		const settle = (statuses: ReadonlyMap<string, ShareStatus>) => {
			if (signal.aborted || this.reads[server] !== read) return;
			this.statuses = new Map([...this.statuses, [server, statuses]]);
			delete this.reads[server];
			if (read.again) this.refresh(path);
		};
		listSharesOn(path).then(
			(shares) => settle(shareStatuses(shares, Date.now())),
			// Claiming links that may be gone is worse than showing none.
			() => settle(new Map())
		);
	}
}

export const shareStatusStore = new ShareStatusStore();
